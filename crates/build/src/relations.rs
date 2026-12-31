//! What a unit says about other norms, always with the literal passage. When in doubt it is only a citation.

use leyes_engine::citation::{parse_strict, Cite};
use leyes_engine::lexicon::NormRef;
use leyes_engine::model::{Label, Relation, UnitKind};
use leyes_engine::text::{words, Token};
use leyes_segment::Segment;
use std::ops::Range;

/// Bytes read before a citation in search of its verb.
const REACH: usize = 240;
/// Bytes read after it in search of an exception.
const AFTER: usize = 200;

const MODIFY: &[&str] = &["modifiquese", "modificase", "modifiquense", "modificanse", "sustituyase", "sustituyese"];
const REPEAL: &[&str] = &["deroguese", "derogase", "deroguense", "deroganse"];
const ADD: &[&str] = &["incorporese", "incorporase", "incorporense", "incorporanse"];
const APPROVE: &[&str] = &["apruebese", "apruebase", "aprobar"];
/// Words that make the action fall on a part of the norm, or that qualify it.
const PART: &[&str] = &[
    "articulo", "articulos", "art", "arts", "numeral", "numerales", "literal", "literales", "inciso", "incisos",
    "parrafo", "parrafos", "disposicion", "disposiciones", "capitulo", "titulo", "anexo", "anexos", "extremo",
    "modificado", "modificada", "aprobado", "aprobada", "reglamento", "excepto", "excepcion", "salvo", "vigente",
    "parte", "partes", "parcial", "parcialmente", "oponga", "opongan", "recupera", "restituye", "mantiene", "lo",
    "cuanto", "respecto", "referente", "relativo", "solo", "unicamente", "rige", "rigen", "entra", "entran",
];
/// Words that may stand between a verb, or a comma, and the norm it falls on.
const POINTS: &[&str] = &[
    "la", "el", "los", "las", "citada", "citado", "referida", "referido", "mencionada", "mencionado", "siguiente",
    "siguientes", "norma", "normas",
];
/// What follows is the usual close of a repeal («y demás normas que se opongan…»), not a reservation.
const CLOSES: &[&str] = &["demas", "toda", "todas", "todo", "todos", "cualquier"];
/// After «en»: how far the repeal goes («en todo lo que se oponga», «en aquel ámbito donde…»).
const EXTENT: &[&str] = &[
    "lo", "todo", "todos", "toda", "todas", "cuanto", "tanto", "aquel", "aquello", "aquellos", "aquella", "aquellas",
];
const JOINS: &[&str] = &["y", "e", "como", "expresamente", "totalmente", "integramente"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// Candidates for the other norm, best first.
    pub norms: Vec<NormRef>,
    pub label: Label,
    pub relation: Relation,
    /// The other norm is the one that acts, on the unit that carries the note.
    pub received: bool,
    /// The whole norm is repealed, with nothing that qualifies it.
    pub total: bool,
    /// Range of the text that states it.
    pub evidence: Range<usize>,
}

pub fn read(text: &str, segment: &Segment) -> Vec<Said> {
    let unit = &text[segment.range.clone()];
    let mut out: Vec<Said> = Vec::new();
    let mut list = List::default();
    for cite in parse_strict(unit).into_iter().filter(|c| !c.norms.is_empty()) {
        if quoted(&unit[..cite.start]) {
            continue;
        }
        for mut said in one(unit, segment, &cite, &mut list) {
            let same = |s: &Said| {
                (&s.norms, s.label, s.relation, s.received) == (&said.norms, said.label, said.relation, said.received)
            };
            if !out.iter().any(same) {
                said.evidence = said.evidence.start + segment.range.start..said.evidence.end + segment.range.start;
                out.push(said);
            }
        }
    }
    out
}

/// An open quotation holds the text of another norm.
fn quoted(before: &str) -> bool {
    before.matches(['“', '«']).count() > before.matches(['”', '»']).count() || before.matches('"').count() % 2 == 1
}

/// The norms that share one verb of repeal: once one of them is only mentioned, those after it are not repealed.
#[derive(Default)]
struct List {
    verb: Option<usize>,
    broken: bool,
}

impl List {
    fn take(&mut self, verb: usize, struck: bool) -> bool {
        self.broken = !struck || (self.broken && self.verb == Some(verb));
        self.verb = Some(verb);
        !self.broken
    }
}

fn one(unit: &str, segment: &Segment, cite: &Cite, list: &mut List) -> Vec<Said> {
    let from = sentence(unit, cite.start);
    let before = words(&unit[from..cite.start]);
    let said = |label, relation, received, total, start| Said {
        norms: cite.norms.clone(),
        label,
        relation,
        received,
        total,
        evidence: start..cite.end,
    };
    if let Some(at) = note(unit, cite.start) {
        let relation = received(&words(&unit[at..cite.start]));
        return relation.map(|r| said(segment.label, r, true, false, at)).into_iter().collect();
    }
    let acts = matches!(segment.kind, UnitKind::Article | UnitKind::ApprovingArticle | UnitKind::Provision);
    let verb = before.iter().enumerate().rev().find_map(|(i, w)| {
        let ahead = |n: usize| i.checked_sub(n).map_or("", |p| before[p].folded.as_str());
        let opens = unit[..from + w.start].trim_end_matches([' ', '*']).ends_with(['\n', '-']) || from + w.start == 0;
        Some((i, verb(&w.folded).or_else(|| looser_verb(&w.folded, [ahead(2), ahead(1)], opens))?))
    });
    let found = verb.filter(|_| acts).map(|(i, relation)| (relation, from + before[i].start, &before[i + 1..]));
    let passive = verb.is_some_and(|(i, _)| before[i].folded.starts_with("derogad"));
    let labels = if cite.articles.is_empty() { vec![Label::NONE] } else { cite.articles.clone() };
    let struck = found.is_some_and(|(relation, verb, between)| {
        relation == Relation::Repeals
            && list.take(verb, !cite.regulation && falls_on(&unit[from..cite.start], between, passive))
            && by_number(&unit[cite.start..cite.end])
    });
    if cite.regulation {
        // It names the regulation, not the norm: only its approval says something about the norm.
        let approves = found.filter(|f| f.0 == Relation::Regulates && segment.label == Label::arabic(1, None));
        return approves.map(|f| said(Label::NONE, f.0, false, false, f.1)).into_iter().collect();
    }
    let (relation, start, between) = match found {
        Some(f) if f.0 != Relation::Regulates => f,
        _ => return labels.into_iter().map(|l| said(l, Relation::Cites, false, false, from)).collect(),
    };
    let partial = |w: &Token| PART.contains(&w.folded.as_str());
    let after = &unit[cite.end..floor(unit, cite.end + AFTER)];
    let after = words(after.split(['.', ';']).next().unwrap_or_default());
    let is = |i: usize, word: &str| after.get(i).is_some_and(|w| w.folded == word);
    let closes = |i: &usize| CLOSES.contains(&after[*i].folded.as_str()) && !(*i > 0 && is(*i - 1, "en"));
    let closing = (0..after.len()).find(closes).unwrap_or(after.len());
    // Once the closing words say what they end («toda norma que se oponga»), what follows limits them.
    let opposed = |i: &usize| after[*i].folded.starts_with("opon");
    let said_all = (closing..after.len()).find(opposed).unwrap_or(after.len());
    let reserved = after[..closing].iter().any(partial)
        || after.iter().any(|w| matches!(w.folded.as_str(), "excepto" | "excepcion" | "salvo"))
        || after[..said_all].iter().any(|w| matches!(w.folded.as_str(), "parte" | "extremo"))
        || after[..said_all].windows(2).any(|w| w[0].folded == "en" && EXTENT.contains(&w[1].folded.as_str()));
    let whole = cite.articles.is_empty() && !between.iter().any(partial);
    // «Derogación parcial» is said in the heading, before the verb.
    let in_part = before.iter().any(|w| w.folded.starts_with("parcial"));
    let total = relation == Relation::Repeals && struck && whole && !in_part && !reserved;
    // Repealing a paragraph, or something the parser could not name, changes the norm but does not end it.
    let relation = match relation {
        Relation::Repeals if !struck && (told_aside(between) || !between.iter().any(partial)) => Relation::Cites,
        Relation::Repeals if !struck => Relation::Modifies,
        Relation::Repeals if cite.articles.is_empty() && !total => Relation::Modifies,
        Relation::Repeals if cite.numeral.is_some() || cite.inciso.is_some() || cite.literal.is_some() => {
            Relation::Modifies
        }
        other => other,
    };
    labels.into_iter().map(|l| said(l, relation, false, total, start)).collect()
}

/// The words between a repeal and a citation tell of something else: who repeals, or what the repealed norm did.
fn told_aside(between: &[Token]) -> bool {
    between.iter().enumerate().any(|(i, w)| match w.folded.as_str() {
        "que" => true,
        "por" => !i.checked_sub(1).is_some_and(|p| between[p].folded.starts_with("aprobad")),
        _ => false,
    })
}

/// A name alone («el Código Penal», «el Texto Único Ordenado de la Ley…») has meant several norms over the years.
fn by_number(cite: &str) -> bool {
    let words = words(cite);
    let ordered = words.first().is_some_and(|w| matches!(w.folded.as_str(), "texto" | "tuo"));
    !ordered && words.iter().any(|w| w.folded.bytes().any(|b| b.is_ascii_digit()))
}

/// The repeal falls on the citation that ends `before`: it follows the verb, or is one more in its list.
/// «queda derogada por la Ley…», «el texto de la Ley…» and «…y restitúyese la Ley…» do not.
fn falls_on(before: &str, between: &[Token], passive: bool) -> bool {
    let points = |w: &Token| POINTS.contains(&w.folded.as_str());
    // After «queda derogada» what is repealed comes next, or it came before.
    let next = |w: &Token| points(w) && !before[..w.start].trim_end().ends_with(',');
    // «Derógase la Ley A. Asimismo, la Ley B regula…»: another sentence. «N°s.» and «1.» are not its end.
    let written = |w: &Token| before[..w.end].rsplit(char::is_whitespace).next().map_or(0, |s| s.chars().count());
    let ended = between.iter().any(|w| written(w) > 3 && before[w.end..].starts_with(". "));
    if ended || told_aside(between) || (passive && !between.first().is_some_and(next)) {
        return false;
    }
    let Some(last) = between.iter().rfind(|w| !points(w)) else { return true };
    let gap = before[last.end..].trim_start();
    // «a)» and «1.» number an item; after a longer word the full stop starts another sentence.
    let numbers = last.folded.len() <= 2 && gap.starts_with([')', '.']);
    JOINS.contains(&last.folded.as_str()) || numbers || gap.starts_with([',', ':', ';', '-', '•'])
}

fn verb(word: &str) -> Option<Relation> {
    [(MODIFY, Relation::Modifies), (REPEAL, Relation::Repeals), (ADD, Relation::Incorporates), (APPROVE, Relation::Regulates)]
        .into_iter()
        .find_map(|(forms, relation)| forms.contains(&word).then_some(relation))
}

/// «Derogar la Ley…» orders only when it opens the paragraph: elsewhere it is a purpose («a fin de derogar»).
/// «derogada» needs its «queda», with no «no» or «si» before it: alone it tells of another repeal.
fn looser_verb(word: &str, [doubt, ahead]: [&str; 2], opens: bool) -> Option<Relation> {
    match word {
        "derogar" if opens => Some(Relation::Repeals),
        "modificar" | "sustituir" if opens => Some(Relation::Modifies),
        "incorporar" if opens => Some(Relation::Incorporates),
        "derogado" | "derogada" | "derogados" | "derogadas"
            if matches!(ahead, "queda" | "quedan") && !matches!(doubt, "no" | "ni" | "tampoco" | "si" | "cuando") =>
        {
            Some(Relation::Repeals)
        }
        _ => None,
    }
}

/// Start of the editorial note `(*) … por` that ends in the citation at `at`.
fn note(unit: &str, at: usize) -> Option<usize> {
    let from = floor(unit, at.saturating_sub(REACH));
    let start = from + unit[from..at].rfind("(*")?;
    (!unit[start..at].contains(".\n")).then_some(start)
}

/// What a note says that the cited norm did to the unit that carries it.
fn received(note: &[Token]) -> Option<Relation> {
    let at = note.iter().position(|w| w.folded == "por")?;
    let does = &note.get(at.checked_sub(1)?)?.folded;
    let whole = note.iter().find(|w| w.folded.bytes().any(|b| !b.is_ascii_digit()))?.folded == "articulo";
    match does.trim_end_matches('s').trim_end_matches(['o', 'a']) {
        "derogad" if whole => Some(Relation::Repeals),
        "incorporad" if whole => Some(Relation::Incorporates),
        "derogad" | "incorporad" | "modificad" | "sustituid" => Some(Relation::Modifies),
        _ => None,
    }
}

/// Start of the sentence that holds `at`, no further back than [`REACH`].
fn sentence(unit: &str, at: usize) -> usize {
    let from = floor(unit, at.saturating_sub(REACH));
    let before = &unit[from..at];
    let cut = [".\n", "\n\n", "; "].iter().filter_map(|mark| Some(before.rfind(mark)? + mark.len())).max();
    from + cut.unwrap_or_else(|| before.find(' ').filter(|_| from > 0).map_or(0, |space| space + 1))
}

fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Vec<Said> {
        let segment = Segment {
            range: 0..text.len(),
            label: Label::arabic(2, None),
            kind: UnitKind::Article,
            context: String::new(),
            heading: None,
            status: leyes_engine::model::Status::Unknown,
            status_basis: None,
            superseded: false,
            amends: false,
        };
        read(text, &segment)
    }

    #[test]
    fn only_an_unqualified_repeal_is_total() {
        let whole = said("Artículo 2.- Derógase la Ley N° 27444.");
        assert_eq!((whole[0].relation, whole[0].total), (Relation::Repeals, true));
        let article = said("Artículo 2.- Derógase el artículo 5 de la Ley N° 27444.");
        assert!(article.iter().all(|s| !s.total));
        assert!(said("Artículo 2.- Derógase la Ley N° 27444, salvo su artículo 3.").iter().all(|s| !s.total));
        assert!(said("Modifíquese: “Derógase la Ley N° 27444.”").is_empty());
    }

    #[test]
    fn an_order_in_the_infinitive_opens_its_paragraph() {
        for text in [
            "ÚNICA. Derogación\nDerogar el Decreto Supremo N° 004-2019-JUS, que aprueba el Texto Único Ordenado.",
            "Artículo 2.- Derogar la Ley N° 27444.",
            "Artículo 2.- Queda derogada la Ley N° 27444.",
        ] {
            let found = said(text);
            assert_eq!((found[0].relation, found[0].total), (Relation::Repeals, true), "{text}");
        }
        for text in ["Artículo 2.- Se busca derogar la Ley N° 27444.", "Artículo 2.- La derogada Ley N° 27444 decía."] {
            assert!(said(text).iter().all(|s| s.relation == Relation::Cites), "{text}");
        }
    }

    #[test]
    fn a_repeal_never_reaches_a_norm_it_only_mentions() {
        for (text, spared) in [
            ("La Ley N° 28015 queda derogada por la Ley N° 30056.", "30056"),
            ("La Ley N° 28015 queda derogada, la Ley N° 30056 rige desde hoy.", "30056"),
            ("La Ley N° 28015 queda derogada al entrar en vigencia la Ley N° 30056.", "30056"),
            ("No queda derogada la Ley N° 27444.", "27444"),
            ("Si queda derogada la Ley N° 27444, rige el Código Civil.", "27444"),
            ("Derogar el Decreto Supremo N° 007-2008-TR, que aprueba el Texto Único Ordenado de la Ley N° 28015.", "28015"),
            ("Deróguese el Decreto Supremo N° 007-2008-TR, que modifica la Ley N° 28015 y la Ley N° 28016.", "28016"),
            ("Deróguese la Ley N° 28015, modificada por la Ley N° 30056.", "30056"),
            ("Deróguese la Ley N° 28015 y restitúyese la Ley N° 27268.", "27268"),
            ("Deróguese el Texto Único Ordenado de la Ley N° 27444.", "27444"),
            ("Deróguese el Código Penal.", "635"),
            ("Deróguese el Decreto Supremo N° 010-2010-PCM, de conformidad con la Ley N° 27444 y la Ley N° 29158.", "29158"),
            ("Derógase la Ley N° 28015. La Ley N° 30056 rige desde mañana.", "30056"),
            ("Derógase la Ley N° 28015, la Ley N° 30056 rige desde mañana.", "30056"),
            ("Derógase la Ley N° 24790 y toda norma que se oponga, a excepción de su artículo 19.", "24790"),
            ("Deróguese la Ley N° 27444, en aquel ámbito geográfico donde se haya asumido competencia.", "27444"),
            ("Deróguese la Ley N° 27444 en todo lo que se oponga a la presente.", "27444"),
            ("Derógase la Ley N° 28015. Asimismo, la Ley N° 30056 regula el régimen.", "30056"),
            ("Deróguese el Decreto Supremo N° 010-2010-PCM. Asimismo, la Ley N° 30056 regula el régimen.", "30056"),
            ("Deróganse la Ley N° 27444 y todas sus modificatorias, en lo que se opongan a la presente Ley.", "27444"),
            ("Derógase la Ley N° 27444 y todas sus modificatorias, en la parte que se opongan a la presente.", "27444"),
            ("Deróguese la Ley N° 27444 en lo referente a tasas.", "27444"),
            ("Deróguese la Ley N° 27444 en cuanto contravenga la presente norma.", "27444"),
            ("Única.- Derogación parcial\nDeróguese la Ley N° 27444, Ley del Procedimiento.", "27444"),
            ("Deróguese la Ley N° 27444 en lo que se oponga a la presente.", "27444"),
        ] {
            let found = said(text);
            let of = |s: &&Said| s.norms.iter().any(|n| format!("{n:?}").contains(spared));
            assert!(found.iter().filter(of).count() > 0, "not cited at all: {text}");
            assert!(found.iter().filter(of).all(|s| !s.total && s.relation != Relation::Repeals), "{text}");
        }
    }

    #[test]
    fn what_limits_the_closing_words_does_not_limit_the_repeal() {
        let text = "Derógase la Ley N° 23853 y toda disposición que se oponga a la presente, en lo que corresponda.";
        assert!(said(text)[0].total);
    }

    #[test]
    fn a_repeal_reaches_every_norm_in_its_list() {
        for text in [
            "Deróganse la Ley N° 28015, la Ley N° 28016 y la Ley N° 28017.",
            "Quedan derogadas las siguientes normas:\na) Ley N° 28015\nb) Ley N° 28016\nc) Ley N° 28017",
            "El régimen anterior concluyó según el artículo 1.\nDeróganse la Ley N° 28015, la Ley N° 28016 y la Ley N° 28017.",
            "Deróganse la Ley N° 28015, la Ley N° 28016, la Ley N° 28017 y demás disposiciones que se opongan a lo dispuesto.",
            "Deróguese la Ley N° 28015, Ley de Fomento, la Ley N° 28016, así como la Ley N° 28017.",
        ] {
            assert_eq!(said(text).iter().filter(|s| s.total).count(), 3, "{text}");
        }
    }

    #[test]
    fn a_note_names_the_norm_that_acts() {
        let found = said("Texto.\n(*) Artículo modificado por el artículo 1 de la Ley N° 28607.");
        assert!(found.iter().any(|s| s.received && s.relation == Relation::Modifies));
    }
}
