//! The norm of a citation: by rank and number, by name or by acronym.

use super::{digits, Cite, Parser, Piece, PieceKind, LINKS, NUMBER_MARKS, UNITS};
use crate::lexicon::{NormRef, ALIASES, SPOKEN};
use crate::model::Rank;
use crate::text;

const RANKS: &[(&[&str], &[Rank])] = &[
    (&["decreto", "supremo", "extraordinario"], &[Rank::Dsext]),
    (&["decreto", "de", "urgencia"], &[Rank::Du]),
    (&["resolucion", "de", "superintendencia"], &[Rank::Res]),
    (&["r", "v", "m"], &[Rank::Rvm]),
    (&["decreto", "legislativo"], &[Rank::Dleg]),
    (&["decreto", "leg"], &[Rank::Dleg]),
    (&["dec", "legislativo"], &[Rank::Dleg]),
    (&["dec", "leg"], &[Rank::Dleg]),
    (&["d", "legislativo"], &[Rank::Dleg]),
    (&["d", "leg"], &[Rank::Dleg]),
    (&["decreto", "ley"], &[Rank::Dley]),
    (&["dec", "ley"], &[Rank::Dley]),
    (&["d", "ley"], &[Rank::Dley]),
    (&["decreto", "urgencia"], &[Rank::Du]),
    (&["d", "u"], &[Rank::Du]),
    (&["decreto", "supremo"], &[Rank::Ds]),
    (&["dec", "supremo"], &[Rank::Ds]),
    (&["d", "s"], &[Rank::Ds]),
    (&["d", "l"], &[Rank::Dleg, Rank::Dley]),
    (&["ley", "organica"], &[Rank::Ley]),
    (&["resolucion", "legislativa"], &[Rank::Rl]),
    (&["resolucion", "suprema"], &[Rank::Rs]),
    (&["resolucion", "ministerial"], &[Rank::Rm]),
    (&["resolucion", "viceministerial"], &[Rank::Rvm]),
    (&["resolucion", "directoral"], &[Rank::Rd]),
    (&["resolucion", "administrativa"], &[Rank::Res]),
    (&["ordenanza", "regional"], &[Rank::OrdReg]),
    (&["ordenanza", "municipal"], &[Rank::OrdMun]),
    (&["r", "s"], &[Rank::Rs]),
    (&["r", "m"], &[Rank::Rm]),
    (&["r", "d"], &[Rank::Rd]),
    (&["ley"], &[Rank::Ley]),
    (&["leyes"], &[Rank::Ley]),
    (&["dleg"], &[Rank::Dleg]),
    (&["dl"], &[Rank::Dleg, Rank::Dley]),
    (&["ds"], &[Rank::Ds]),
    (&["du"], &[Rank::Du]),
    (&["rs"], &[Rank::Rs]),
    (&["rm"], &[Rank::Rm]),
    (&["rvm"], &[Rank::Rvm]),
    (&["rd"], &[Rank::Rd]),
    (&["resolucion"], &[Rank::Res]),
    (&["res"], &[Rank::Res]),
    (&["ordenanza"], &[Rank::OrdMun, Rank::OrdReg]),
];

/// Decree-laws in force today are numbered above this; legislative decrees are far below it.
const FIRST_MODERN_DECREE_LAW: u32 = 10_000;

impl Parser<'_> {
    pub(super) fn norm(&self, i: usize) -> Option<Piece> {
        let (base, tuo) = match self.word(i) {
            "tuo" => (self.skip(i + 1, LINKS), true),
            "texto" if self.starts(i, &["texto", "unico", "ordenado"]) => {
                (self.skip(i + 3, LINKS), true)
            }
            _ => (i, false),
        };
        let (to, norms, kind) = match (self.name(base), self.numbered(base)) {
            (Some(name), Some(number)) if name.0 >= number.0 => name,
            (_, Some(number)) => number,
            (Some(name), None) => name,
            (None, None) => return None,
        };
        let norms = if tuo && kind == PieceKind::Numbered {
            tuo_of(norms)
        } else {
            norms
        };
        let before = i
            - (1..=2)
                .take_while(|&k| k <= i && LINKS.contains(&self.word(i - k)))
                .count();
        let regulation = before < i && before > 0 && self.word(before - 1) == "reglamento";
        let from = if regulation { before - 1 } else { i };
        Some(Piece {
            from,
            to,
            kind,
            cite: Cite {
                norms,
                regulation,
                ..Cite::default()
            },
        })
    }

    pub(super) fn name(&self, i: usize) -> Option<(usize, Vec<NormRef>, PieceKind)> {
        self.exact_name(i).or_else(|| self.misspelt_name(i))
    }

    /// A name of several words where some is spelt the way it sounds: `codigo prosesal sivil`.
    pub(super) fn misspelt_name(&self, i: usize) -> Option<(usize, Vec<NormRef>, PieceKind)> {
        if self.strict || self.word(i).is_empty() {
            return None;
        }
        let first = text::sound(self.word(i));
        let fits = |sounds: &[String], slips: usize| {
            let mut left = slips;
            let close = |(k, sound): (usize, &String)| {
                let heard = text::sound(self.word(i + k));
                heard == *sound || (left > 0 && text::lacks_a_letter(&heard, sound) && { left -= 1; true })
            };
            sounds.iter().enumerate().all(close) && (i + 1..i + sounds.len()).all(|k| self.joined(k))
        };
        let sounds_like = SPOKEN.get(&first).and_then(|names| names.iter().find(|(sounds, _)| fits(sounds, 0)));
        let (_, alias) = sounds_like.or_else(|| {
            let near = SPOKEN.iter().filter(|(sound, _)| **sound == first || text::lacks_a_letter(&first, sound));
            near.flat_map(|(_, names)| names).filter(|(sounds, _)| fits(sounds, 1)).max_by_key(|(s, a)| (s.len(), &a.words))
        })?;
        let kind = if alias.loose { PieceKind::Loose } else { PieceKind::Name };
        Some((i + alias.words.len(), alias.norms.clone(), kind))
    }

    pub(super) fn exact_name(&self, i: usize) -> Option<(usize, Vec<NormRef>, PieceKind)> {
        for alias in ALIASES.get(self.word(i))? {
            let to = i + alias.words.len();
            if !self.starts(i, &alias.words) || !(i + 1..to).all(|k| self.joined(k)) {
                continue;
            }
            if alias.acronym && self.strict && self.raw(i).bytes().any(|b| b.is_ascii_lowercase()) {
                continue;
            }
            // «C.P. Const.» is the Código Procesal Constitucional, not the CP.
            if alias.acronym && self.word(to).starts_with("const") && self.gap(to).trim_matches(['.', ' ']).is_empty() {
                continue;
            }
            // Laws write the Constitución with a capital: «la constitución» is the act of setting something up.
            let common = self.strict && self.raw(i).starts_with('c');
            if alias.words == ["constitucion"] && (common || self.is_incorporation(to)) {
                continue;
            }
            let kind = if alias.loose {
                PieceKind::Loose
            } else if alias.acronym {
                PieceKind::Acronym
            } else {
                PieceKind::Name
            };
            return Some((to, alias.norms.clone(), kind));
        }
        None
    }

    /// "Constitución de una empresa" is the act of setting it up.
    pub(super) fn is_incorporation(&self, after: usize) -> bool {
        matches!(self.word(after), "de" | "del" | "en" | "y")
            && !matches!(self.word(after + 1), "1993" | "peru" | "estado")
            && !self.starts(after + 1, &["la", "republica"])
    }

    pub(super) fn numbered(&self, i: usize) -> Option<(usize, Vec<NormRef>, PieceKind)> {
        let (words, ranks) = RANKS.iter().find(|(words, _)| self.starts(i, words))?;
        let at = i + words.len();
        let to = self.skip(at, NUMBER_MARKS);
        let rank = ranks[0];
        let plain = matches!(rank, Rank::Ley | Rank::Dleg | Rank::Dley);
        if !plain {
            let (end, numbers) = self.compound_number(to)?;
            let norms = numbers
                .iter()
                .flat_map(|n| ranks.iter().map(move |r| (*r, n.clone())))
                .collect();
            return Some((end, norms, PieceKind::Numbered));
        }
        let (end, number) = self.plain_number(to)?;
        if (rank == Rank::Ley && number < 100) || UNITS.contains(&self.word(end)) {
            return None;
        }
        let mut ranks = ranks.to_vec();
        if ranks == [Rank::Dleg, Rank::Dley] && number >= FIRST_MODERN_DECREE_LAW {
            ranks.reverse();
        }
        let norms = ranks.into_iter().map(|r| (r, number.to_string())).collect();
        Some((end, norms, PieceKind::Numbered))
    }

    /// `27444`, `27.444`, `27,444`.
    pub(super) fn plain_number(&self, i: usize) -> Option<(usize, u32)> {
        let head = digits(self.word(i))?;
        let tail = self.word(i + 1);
        if head.len() <= 2 && tail.len() == 3 && matches!(self.gap(i + 1), "." | ",") {
            if let Some(tail) = digits(tail) {
                return Some((i + 2, format!("{head}{tail}").parse().ok()?));
            }
        }
        (head.len() <= 5).then_some(())?;
        Some((i + 1, head.parse().ok()?))
    }

    /// `003-97-TR`: the number padded to three digits, the year, and the issuer if any. The year is
    /// tried as written and then in its other length, since sources print both.
    pub(super) fn compound_number(&self, i: usize) -> Option<(usize, Vec<String>)> {
        let head = digits(self.word(i))?;
        let year = digits(self.word(i + 1)).filter(|y| matches!(y.len(), 2 | 4))?;
        let dash = |k: usize| matches!(self.gap(k).trim(), "-" | "–" | "—" | "/" | "‑");
        let issuer = |k: usize| {
            let w = self.word(k);
            (2..=12).contains(&w.len()) && w.bytes().any(|b| b.is_ascii_alphabetic())
        };
        let spaced = !self.strict
            && self.gap(i + 1) == " "
            && issuer(i + 2)
            && !LINKS.contains(&self.word(i + 2));
        if !dash(i + 1) && !spaced {
            return None;
        }
        let mut end = i + 2;
        let mut tail = String::new();
        if spaced && self.gap(end) == " " {
            tail = format!("-{}", self.word(end));
            end += 1;
        }
        while end < i + 6 && dash(end) && (issuer(end) || digits(self.word(end)).is_some()) {
            let separator = if self.gap(end).trim() == "/" {
                '/'
            } else {
                '-'
            };
            tail.push(separator);
            tail.push_str(self.word(end));
            end += 1;
        }
        let trimmed = head.trim_start_matches('0');
        let padded = format!("{trimmed:0>3}");
        let other = match year.len() {
            4 if year.starts_with("19") => Some(year[2..].to_string()),
            2 => Some(format!(
                "{}{year}",
                if year.starts_with(['0', '1', '2']) {
                    "20"
                } else {
                    "19"
                }
            )),
            _ => None,
        };
        let mut numbers = vec![format!("{padded}-{year}{tail}")];
        numbers.extend(other.map(|y| format!("{padded}-{y}{tail}")));
        if head != padded {
            numbers.push(format!("{head}-{year}{tail}"));
        }
        Some((end, numbers))
    }

    // --- articles --------------------------------------------------------------------------
}

/// Drops repeated candidates and keeps their order. An organic law needs none of its own: its id is the
/// id of the law with that number.
pub(super) fn distinct(norms: Vec<NormRef>) -> Vec<NormRef> {
    let mut out: Vec<NormRef> = Vec::with_capacity(norms.len());
    for norm in norms {
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    out
}

/// The consolidated text of a law has its own number; the law stays as second choice.
fn tuo_of(norms: Vec<NormRef>) -> Vec<NormRef> {
    let known = ALIASES.get("tuo").into_iter().flatten().find(|alias| {
        let [_, rank, number] = alias.words[..] else {
            return false;
        };
        norms.iter().any(|(r, n)| r.slug() == rank && n == number)
    });
    match known {
        Some(alias) => alias.norms.iter().cloned().chain(norms).collect(),
        None => norms,
    }
}
