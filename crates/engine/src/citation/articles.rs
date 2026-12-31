//! The articles, numerals and provisions of a citation.

use super::{digits, Cite, Parser, Piece, PieceKind, LINKS, NUMBER_MARKS, UNITS};
use crate::model::{parse_roman, Label, Rank};

const ARTICLE_MARKS: &[&str] = &["articulo", "art", "artic", "articulos", "arts"];

/// Longest range of articles that is spelled out one by one.
const MAX_RANGE: u16 = 60;
/// Articles one citation can name; the rest of a longer list is dropped.
const MOST_ARTICLES: usize = 100;
/// Levels of a numeral (`2.1.3`) and subdivisions of one citation. No norm goes further, and without an end a
/// long chain would be read again from each of its positions.
const MOST_LEVELS: usize = 6;

/// Articles of the Constitution of 1993; a larger bare number next to it is a year.
const LAST_CONSTITUTION_ARTICLE: u16 = 206;

impl Parser<'_> {
    pub(super) fn articles(&self, i: usize) -> Option<Piece> {
        let mut cite = Cite::default();
        let mut at = i;
        // "inciso 24 del artículo 2", "literal e) del artículo 29"
        for _ in 0..MOST_LEVELS {
            let Some(next) = self.subdivision(at, &mut cite) else { break };
            at = self.skip(next, &["de", "del", "el", "y"]);
        }
        let preliminary = self.preliminary(at);
        let start = preliminary.map_or(at, |k| self.skip(k, LINKS));
        let to = if ARTICLE_MARKS.contains(&self.word(start)) {
            let plural = self.word(start).ends_with('s');
            let first = self.skip(start + 1, NUMBER_MARKS);
            self.article_list(first, plural, &mut cite)?
        } else if let Some((to, label)) = self.provision(start) {
            cite.articles.push(label);
            to
        } else if let Some((to, label)) = self.glued_article(start) {
            cite.articles.push(label);
            to
        } else if let Some((to, label)) = self.bare_before_norm(start) {
            cite.articles.push(label);
            to
        } else if preliminary.is_some() {
            let n = parse_roman(self.word(start))?;
            cite.articles.push(Label::roman(n));
            start + 1
        } else {
            return None;
        };
        let to = self.subdivisions(to, &mut cite);
        let to = self.preliminary(self.skip(to, LINKS)).unwrap_or(to);
        Some(Piece {
            from: i,
            to,
            cite,
            kind: PieceKind::Articles,
        })
    }

    /// Token after "título preliminar" or "TP".
    pub(super) fn preliminary(&self, i: usize) -> Option<usize> {
        if self.starts(i, &["titulo", "preliminar"]) {
            return Some(i + 2);
        }
        (self.raw(i) == "TP" || self.starts(i, &["t", "p"]))
            .then(|| i + if self.word(i) == "t" { 2 } else { 1 })
    }

    pub(super) fn article_list(&self, first: usize, plural: bool, cite: &mut Cite) -> Option<usize> {
        let (mut to, label) = self.article_number(first, cite)?;
        cite.articles.push(label);
        loop {
            if cite.articles.len() >= MOST_ARTICLES {
                cite.articles.truncate(MOST_ARTICLES);
                return Some(to);
            }
            let word = self.word(to);
            let range = matches!(word, "a" | "al") && (plural || !self.strict);
            let and = matches!(word, "y" | "e" | "o" | "u");
            let comma = plural && self.gap(to).trim() == ",";
            if !(range || and || comma) || (and && !plural && self.strict) {
                return Some(to);
            }
            let mut at = if range || and {
                self.skip(to + 1, &["el", "los"])
            } else {
                to
            };
            at = self.skip(at, &["y", "e"]);
            let Some((next, label)) = self.article_number(at, cite) else {
                return Some(to);
            };
            if UNITS.contains(&self.word(next)) {
                return Some(to);
            }
            let last = cite.articles.last().map_or(0, |l| l.number());
            if range && label.kind() == crate::model::LabelKind::Arabic && label.number() > last {
                let end = label.number().min(last.saturating_add(MAX_RANGE));
                cite.articles
                    .extend((last + 1..end).map(|n| Label::arabic(n, None)));
            }
            cite.articles.push(label);
            to = next;
        }
    }

    /// Arabic with optional letter, Roman, or an ordinal in words.
    pub(super) fn article_number(&self, i: usize, cite: &mut Cite) -> Option<(usize, Label)> {
        let word = self.word(i);
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            return self.arabic(i, cite);
        }
        if let Some(n) = parse_roman(word) {
            return Some((i + 1, Label::roman(n)));
        }
        let (to, n) = self.ordinal(i)?;
        Some((to, Label::arabic(n.max(1), None)))
    }

    pub(super) fn arabic(&self, i: usize, cite: &mut Cite) -> Option<(usize, Label)> {
        let word = self.word(i);
        let digits_len = word.bytes().take_while(u8::is_ascii_digit).count();
        let (head, letters) = word.split_at(digits_len);
        let mut number = head.to_string();
        let mut to = i + 1;
        let next = self.word(to);
        if letters.is_empty() && self.gap(to) == "." && digits(next).is_some() {
            if next.len() == 3 && head.len() == 1 {
                number.push_str(next);
            } else {
                cite.numeral = Some(format!("{head}.{next}"));
            }
            to += 1;
            while cite.numeral.is_some() && to < i + MOST_LEVELS && self.gap(to) == "." && digits(self.word(to)).is_some() {
                let more = format!(".{}", self.word(to));
                cite.numeral.as_mut()?.push_str(&more);
                to += 1;
            }
        }
        let number: u16 = number.parse().ok().filter(|n| *n > 0)?;
        let mut suffix = match letters.len() {
            0 => None,
            1 if !matches!(letters, "o") => letters.chars().next(),
            _ if ["o", "ro", "do", "to", "er", "mo", "vo", "no", "ero"].contains(&letters) => None,
            _ => return None,
        };
        if suffix.is_none() && self.letter_suffix(to) {
            suffix = self.word(to).chars().next();
            to += 1;
        }
        Some((to, Label::arabic(number, suffix)))
    }

    /// The `B` of `108-B`, also `108° - B`, and `108 B` in a question.
    pub(super) fn letter_suffix(&self, i: usize) -> bool {
        let word = self.word(i);
        if word.len() != 1 || !word.as_bytes()[0].is_ascii_alphabetic() {
            return false;
        }
        let gap = self.gap(i).trim_start_matches(['°', 'º', '"', '\'']).trim();
        let capital = self.raw(i).bytes().all(|b| b.is_ascii_uppercase());
        match gap {
            "-" | "–" | "‑" => capital || !self.strict,
            "" => {
                !matches!(word, "y" | "o" | "e" | "u" | "a" | "d" | "n" | "t")
                    && (capital || !self.strict)
            }
            _ => false,
        }
    }

    pub(super) fn glued_article(&self, i: usize) -> Option<(usize, Label)> {
        let rest = self.word(i).strip_prefix("art")?;
        let number = digits(rest)?.parse().ok()?;
        let letter = self.letter_suffix(i + 1);
        let suffix = letter.then(|| self.word(i + 1).chars().next()).flatten();
        Some((i + 1 + usize::from(letter), Label::arabic(number, suffix)))
    }

    /// `1351 del Código Civil`, `108-B CP`: a number is an article when a norm follows it.
    pub(super) fn bare_before_norm(&self, i: usize) -> Option<(usize, Label)> {
        if self.strict || !self.word(i).starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let mut scratch = Cite::default();
        let (to, label) = self.arabic(i, &mut scratch)?;
        if scratch.numeral.is_some() || self.is_year(i) {
            return None;
        }
        let after = self.skip(self.subdivisions(to, &mut scratch), LINKS);
        let linked = after > to;
        let (_, _, kind) = self
            .name(after)
            .or_else(|| self.numbered(after).filter(|_| linked))?;
        // "una moto de 110 cc"
        let engine = kind == PieceKind::Acronym
            && self.word(after) == "cc"
            && (0..self.toks.len())
                .any(|k| self.word(k).starts_with("moto") || self.word(k).starts_with("cilindr"));
        (!engine && self.joined(after)).then_some((to, label))
    }

    /// "la ley de 1984", "en 1993 la constitución"
    pub(super) fn is_year(&self, i: usize) -> bool {
        matches!(self.word(i).parse(), Ok(1900..=2100u16))
            && i > 0
            && matches!(self.word(i - 1), "de" | "del" | "en" | "ano" | "desde")
    }

    /// `CC 1351`, `constitución 2 inciso 24`: a number right after a norm, in a question.
    pub(super) fn bare_after(&self, norm: Option<&Piece>) -> Option<Piece> {
        let norm = norm.filter(|n| !self.strict && n.kind != PieceKind::Articles)?;
        let from = norm.to;
        if !self.word(from).starts_with(|c: char| c.is_ascii_digit())
            || !self.gap(from).trim_matches([' ', ',']).is_empty()
        {
            return None;
        }
        let mut cite = Cite::default();
        let (to, label) = self.arabic(from, &mut cite)?;
        let (rank, number) = norm.cite.norms.first()?;
        let civil_code = (*rank, number.as_str()) == (Rank::Dleg, "295");
        let year = match rank {
            Rank::Const => label.number() > LAST_CONSTITUTION_ARTICLE,
            _ => !civil_code && (1900..=2100).contains(&label.number()),
        };
        if year || UNITS.contains(&self.word(to)) || self.gap(to).contains('%') {
            return None;
        }
        // "ley 29733 14 de julio"
        if self.word(to) == "de" && UNITS.contains(&self.word(to + 1)) {
            return None;
        }
        cite.articles.push(label);
        let to = self.subdivisions(to, &mut cite);
        Some(Piece {
            from,
            to,
            cite,
            kind: PieceKind::Articles,
        })
    }

    pub(super) fn subdivisions(&self, mut to: usize, cite: &mut Cite) -> usize {
        for _ in 0..MOST_LEVELS {
            let Some(next) = self.subdivision(self.skip(to, &["y"]), cite) else { break };
            to = next;
        }
        to
    }

    /// `inciso 24`, `numeral 2.1`, `literal e)`. Returns the token after it.
    pub(super) fn subdivision(&self, i: usize, cite: &mut Cite) -> Option<usize> {
        let slot = match self.word(i) {
            "inciso" | "inc" | "incisos" => &mut cite.inciso,
            "numeral" | "num" | "numerales" => &mut cite.numeral,
            "literal" | "lit" | "literales" => &mut cite.literal,
            _ => return None,
        };
        let value = self.word(i + 1);
        let letter = value.len() == 1 && value.as_bytes()[0].is_ascii_alphabetic();
        if !letter && digits(value).is_none() || !self.joined(i + 1) {
            return None;
        }
        let mut value = value.to_string();
        let mut to = i + 2;
        while !letter && to < i + 1 + MOST_LEVELS && self.gap(to) == "." && digits(self.word(to)).is_some() {
            value.push('.');
            value.push_str(self.word(to));
            to += 1;
        }
        slot.get_or_insert(value);
        Some(to)
    }

    // --- provisions ------------------------------------------------------------------------

    pub(super) fn provision(&self, i: usize) -> Option<(usize, Label)> {
        if let Some((at, n)) = self.ordinal(i) {
            let (to, group) = self.provision_name(at)?;
            return Some((to, Label::provision(group, n)));
        }
        // "disposición complementaria final primera"
        let (at, group) = self.provision_name(i)?;
        let (to, n) = self.ordinal(at)?;
        Some((to, Label::provision(group, n)))
    }

    pub(super) fn provision_name(&self, i: usize) -> Option<(usize, usize)> {
        let short = match self.word(i) {
            "dcf" => 2,
            "dct" => 3,
            "dcm" => 4,
            "dcd" => 5,
            _ => 0,
        };
        if short > 0 {
            return Some((i + 1, short));
        }
        if !matches!(self.word(i), "disposicion" | "disposiciones" | "disp") {
            return None;
        }
        let mut group = 0;
        let mut to = i + 1;
        loop {
            let at = if group > 0 { self.skip(to, &["y"]) } else { to };
            let found = match self.word(at).trim_end_matches('s') {
                "complementaria" | "comp" => 1,
                "final" | "finale" => 2,
                "transitoria" => 3,
                "modificatoria" => 4,
                "derogatoria" => 5,
                _ => return Some((to, group)),
            };
            if group <= 1 {
                group = found;
            }
            to = at + 1;
        }
    }

    /// Ordinal in words or figures; "única" is 0.
    pub(super) fn ordinal(&self, i: usize) -> Option<(usize, u16)> {
        const UNITS: &[&str] = &[
            "unic",
            "primer",
            "segund",
            "tercer",
            "cuart",
            "quint",
            "sext",
            "septim",
            "octav",
            "noven",
            "decim",
            "undecim",
            "duodecim",
            "decimotercer",
            "decimocuart",
            "decimoquint",
            "decimosext",
            "decimoseptim",
            "decimoctav",
            "decimonoven",
            "vigesim",
        ];
        const TENS: &[(&str, u16)] = &[
            ("decim", 10),
            ("vigesim", 20),
            ("trigesim", 30),
            ("cuadragesim", 40),
            ("quincuagesim", 50),
            ("sexagesim", 60),
            ("septuagesim", 70),
            ("octogesim", 80),
            ("nonagesim", 90),
        ];
        let base = |k: usize| {
            let w = self.word(k);
            if w == "primer" || w == "tercer" {
                w
            } else {
                w.strip_suffix(['a', 'o']).unwrap_or("")
            }
        };
        let unit = |k: usize| UNITS.iter().position(|u| *u == base(k)).map(|n| n as u16);
        let word = self.word(i);
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            let figures = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
            let ending = &word[figures.len()..];
            let known = ["", "a", "ra", "da", "ta", "ma", "va", "na", "era"].contains(&ending);
            return known
                .then(|| figures.parse().ok())
                .flatten()
                .map(|n| (i + 1, n));
        }
        if let Some((_, ten)) = TENS.iter().find(|(name, _)| *name == base(i)) {
            return match unit(i + 1).filter(|n| (1..=9).contains(n)) {
                Some(n) => Some((i + 2, ten + n)),
                None => Some((i + 1, *ten)),
            };
        }
        unit(i).map(|n| (i + 1, n))
    }

    // --- putting the pieces together -------------------------------------------------------
}
