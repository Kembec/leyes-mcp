//! Citations of Peruvian norms as people and texts write them.
//!
//! One parser, two modes. [`parse`] reads a question, where `CC 1351` is a citation. [`parse_strict`]
//! reads legal text, where a bare number is not one: it asks for a marker such as `artículo` or `Ley N°`.

use crate::lexicon::{NormRef, ALIASES};
use crate::model::Label;
use crate::text;

mod articles;
mod norms;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cite {
    /// Byte range in the text given.
    pub start: usize,
    pub end: usize,
    /// Candidates, best first; the caller keeps the first that exists. Empty when the text cites an
    /// article without naming its norm.
    pub norms: Vec<NormRef>,
    pub articles: Vec<Label>,
    pub numeral: Option<String>,
    pub inciso: Option<String>,
    pub literal: Option<String>,
    /// The text names the regulation of `norms`, not `norms` themselves.
    pub regulation: bool,
}

pub fn parse(text: &str) -> Vec<Cite> {
    Parser::new(text, false).run()
}

pub fn parse_strict(text: &str) -> Vec<Cite> {
    Parser::new(text, true).run()
}

struct Tok {
    start: usize,
    end: usize,
    word: (usize, usize),
}

struct Parser<'a> {
    text: &'a str,
    folded: String,
    toks: Vec<Tok>,
    strict: bool,
}

/// A recognised piece, from token `from` up to and excluding `to`.
struct Piece {
    from: usize,
    to: usize,
    cite: Cite,
    kind: PieceKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PieceKind {
    /// Named by rank and number.
    Numbered,
    Name,
    Acronym,
    /// A name with an everyday sense: counts only next to an article.
    Loose,
    Articles,
}

const NUMBER_MARKS: &[&str] = &["n", "no", "nro", "nros", "num", "numero", "numeros"];
/// Words after a number that make it a quantity or a date.
const UNITS: &[&str] = &[
    "trabajador",
    "trabajadores",
    "empleados",
    "dia",
    "dias",
    "ano",
    "anos",
    "mes",
    "meses",
    "hora",
    "horas",
    "sol",
    "soles",
    "dolares",
    "uit",
    "por",
    "veces",
    "semanas",
    "minutos",
    "hijos",
    "personas",
    "metros",
    "m2",
    "km",
    "kg",
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "setiembre",
    "octubre",
    "noviembre",
    "diciembre",
    "mil",
    "millones",
];
/// Words people shorten inside the name of a norm.
const SHORT: &[(&str, &str)] = &[
    ("cod", "codigo"),
    ("gral", "general"),
    ("org", "organica"),
    ("proc", "procesal"),
    ("trib", "tributario"),
];
const LINKS: &[&str] = &["de", "del", "la", "el", "los", "las"];

impl<'a> Parser<'a> {
    fn new(text: &'a str, strict: bool) -> Self {
        let mut folded = String::with_capacity(text.len());
        let mut toks = Vec::new();
        text::for_each_word(text, |start, end, w| {
            let from = folded.len();
            folded.push_str(w);
            toks.push(Tok {
                start,
                end,
                word: (from, folded.len()),
            });
        });
        let mut parser = Parser {
            text,
            folded,
            toks,
            strict,
        };
        if !strict {
            parser.complete();
        }
        parser
    }

    /// People write names short: «C.T.» is CT and «ley gral» is «ley general».
    fn complete(&mut self) {
        let mut i = 0;
        while i < self.toks.len() {
            let letter = |k: usize| self.word(k).len() == 1 && self.word(k).as_bytes()[0].is_ascii_alphabetic();
            let mut to = i;
            while letter(to) && (to == i || self.gap(to) == ".") {
                to += 1;
            }
            // «C.P.Const.» is not CP, and «R.L.I.R.» is not LIR: the letters count all together or not at all.
            let run = to;
            let joined: String = (i..to).map(|k| self.word(k)).collect();
            let known = to > i + 1 && self.gap(to) != "." && ALIASES.get(joined.as_str()).is_some_and(|names| names.iter().any(|a| a.acronym));
            let written = if known {
                Some(joined)
            } else {
                to = i + 1;
                SHORT.iter().find(|(short, _)| *short == self.word(i)).map(|(_, whole)| (*whole).to_string())
            };
            if let Some(word) = written {
                let from = self.folded.len();
                self.folded.push_str(&word);
                let (start, end) = (self.toks[i].start, self.toks[to - 1].end);
                self.toks.splice(i..to, [Tok { start, end, word: (from, self.folded.len()) }]);
            }
            i = if known { i + 1 } else { run.max(i + 1) };
        }
    }

    fn word(&self, i: usize) -> &str {
        self.toks
            .get(i)
            .map_or("", |t| &self.folded[t.word.0..t.word.1])
    }

    /// Raw text between token `i` and the one before it.
    fn gap(&self, i: usize) -> &str {
        match (
            i.checked_sub(1).and_then(|p| self.toks.get(p)),
            self.toks.get(i),
        ) {
            (Some(a), Some(b)) => &self.text[a.end..b.start],
            _ => "",
        }
    }

    fn raw(&self, i: usize) -> &str {
        self.toks.get(i).map_or("", |t| &self.text[t.start..t.end])
    }

    /// A gap that does not close a sentence or a line of ideas.
    fn joined(&self, i: usize) -> bool {
        let gap = self.gap(i);
        !gap.contains([';', ':', '?', '!']) && !gap.contains("\n\n")
    }

    fn starts(&self, i: usize, words: &[&str]) -> bool {
        words
            .iter()
            .enumerate()
            .all(|(k, w)| self.word(i + k) == *w)
    }

    fn skip(&self, mut i: usize, words: &[&str]) -> usize {
        while words.contains(&self.word(i)) {
            i += 1;
        }
        i
    }

    fn run(&self) -> Vec<Cite> {
        let mut pieces: Vec<Piece> = Vec::new();
        let mut i = 0;
        while i < self.toks.len() {
            match self.articles(i).or_else(|| self.norm(i)) {
                Some(piece) => {
                    i = piece.to;
                    pieces.push(piece);
                    if let Some(bare) = self.bare_after(pieces.last()) {
                        i = bare.to;
                        pieces.push(bare);
                    }
                }
                None => i += 1,
            }
        }
        self.join(self.merge_names(pieces))
    }

    // --- norms -----------------------------------------------------------------------------

    /// "Código Civil, Decreto Legislativo 295" and "… aprobado por Decreto Supremo …" are one norm.
    fn merge_names(&self, pieces: Vec<Piece>) -> Vec<Piece> {
        let mut out: Vec<Piece> = Vec::with_capacity(pieces.len());
        for piece in pieces {
            let Some(last) = out.last_mut().filter(|l| l.is_norm() && piece.is_norm()) else {
                out.push(piece);
                continue;
            };
            let between = last.to..piece.from;
            let joined = (last.to..=piece.from).all(|k| self.joined(k));
            let same = piece.cite.norms.iter().any(|n| last.cite.norms.contains(n));
            let filler = ["aprobado", "aprobada", "por", "mediante", "el", "la", "con"];
            let approved = between.clone().any(|k| self.word(k).starts_with("aprobad"))
                && between.clone().all(|k| filler.contains(&self.word(k)));
            if !joined || !(approved || same && between.is_empty()) {
                out.push(piece);
                continue;
            }
            if approved {
                last.cite.norms.splice(0..0, piece.cite.norms);
                last.cite.regulation = false;
            }
            last.kind = PieceKind::Numbered;
            last.to = piece.to;
        }
        out
    }

    /// Binds articles to their norm: the one that follows ("art. 5 de la Ley 1") before the one that
    /// precedes ("Ley 1, art. 5").
    fn join(&self, pieces: Vec<Piece>) -> Vec<Cite> {
        const AFTER_NORM: &[&str] = &["en", "su", "sus", "el", "los", "del", "de"];
        let after_norm = if self.strict {
            &AFTER_NORM[..3]
        } else {
            AFTER_NORM
        };
        let mut out = Vec::with_capacity(pieces.len());
        let mut pieces = pieces.into_iter().peekable();
        while let Some(mut piece) = pieces.next() {
            let forward = |a: &Piece, b: &Piece| {
                !a.is_norm() && b.is_norm() && self.linked(a.to, b.from, LINKS)
            };
            if let Some(next) = pieces.next_if(|next| forward(&piece, next)) {
                piece.absorb(next);
            } else if piece.is_norm() {
                if let Some(next) = pieces
                    .next_if(|next| !next.is_norm() && self.linked(piece.to, next.from, after_norm))
                {
                    match pieces.next_if(|third| forward(&next, third)) {
                        Some(third) => {
                            self.close(piece, &mut out);
                            piece = next;
                            piece.absorb(third);
                        }
                        None => piece.absorb(next),
                    }
                }
            }
            self.close(piece, &mut out);
        }
        out
    }

    fn close(&self, mut piece: Piece, out: &mut Vec<Cite>) {
        // Inside a longer text a lone acronym is too short to be sure of ("CP" is also a postcode).
        if piece.kind == PieceKind::Loose && piece.cite.articles.is_empty() {
            return;
        }
        let alone = piece.kind == PieceKind::Acronym && piece.cite.articles.is_empty();
        if alone && (self.strict || self.toks.len() > 3) && !self.sure_acronym(&piece) {
            return;
        }
        piece.cite.start = self.toks[piece.from].start;
        piece.cite.end = self.toks[piece.to - 1].end;
        piece.cite.norms = norms::distinct(piece.cite.norms);
        out.push(piece.cite);
    }

    fn sure_acronym(&self, piece: &Piece) -> bool {
        let raw = self.raw(piece.to - 1);
        raw.len() > 2 && raw.bytes().all(|b| b.is_ascii_uppercase())
    }

    fn linked(&self, from: usize, to: usize, words: &[&str]) -> bool {
        (from..=to).all(|k| self.joined(k)) && (from..to).all(|k| words.contains(&self.word(k)))
    }
}

impl Piece {
    fn is_norm(&self) -> bool {
        self.kind != PieceKind::Articles
    }

    fn absorb(&mut self, other: Piece) {
        self.to = other.to;
        self.kind = PieceKind::Numbered;
        let (a, b) = (&mut self.cite, other.cite);
        a.norms.extend(b.norms);
        a.articles.extend(b.articles);
        a.regulation |= b.regulation;
        a.numeral = a.numeral.take().or(b.numeral);
        a.inciso = a.inciso.take().or(b.inciso);
        a.literal = a.literal.take().or(b.literal);
    }
}

fn digits(word: &str) -> Option<&str> {
    (!word.is_empty() && word.bytes().all(|b| b.is_ascii_digit())).then_some(word)
}

#[cfg(test)]
#[path = "citation_tests.rs"]
mod tests;
