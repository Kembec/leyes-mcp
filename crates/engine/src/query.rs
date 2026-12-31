//! What a question asks for: its terms with their weights, its filters, and the norms it names.

use fst::automaton::{Automaton, Str};
use fst::{IntoStreamer, Streamer};

use crate::citation::Cite;
use crate::container::DataError;
use crate::layout::{jurisdiction_code, NormRow, Tables};
use crate::lexicon::{self, NormRef};
use crate::model::{Day, Have, Rank, Relation, Status, NO_DATE};
use crate::text;

/// Conditions a result has to meet. The default asks for nothing.
#[derive(Debug, Clone, Default)]
pub struct Filters {
    pub ranks: Vec<Rank>,
    pub from: Option<Day>,
    pub to: Option<Day>,
    pub status: Option<Status>,
    /// `pe` for national norms, or a region such as `pe-cus`.
    pub jurisdiction: Option<String>,
    /// A norm as people write it: only its articles are searched.
    pub norm: Option<String>,
}

impl Filters {
    /// Whether every norm passes, `norm` aside.
    pub fn is_open(&self) -> bool {
        self.ranks.is_empty()
            && self.from.is_none()
            && self.to.is_none()
            && self.status.is_none()
            && self.jurisdiction.is_none()
    }

    /// A norm without a date never passes a date filter: its date is not known to be inside.
    pub fn accept(&self, row: &NormRow) -> bool {
        let dated = row.published != NO_DATE;
        (self.ranks.is_empty() || self.ranks.contains(&row.rank))
            && self.from.is_none_or(|from| dated && row.published >= from)
            && self.to.is_none_or(|to| dated && row.published <= to)
            && self.status.is_none_or(|status| row.status == status)
            && self.jurisdiction.as_deref().is_none_or(|j| jurisdiction_code(j) == row.jurisdiction)
    }
}

/// A term to look up in the index.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryTerm {
    pub term: String,
    /// 1 for a word the person wrote, less for one the lexicon added.
    pub weight: f32,
    pub written: bool,
}

/// Terms of the question and of its legal vocabulary, without repeats: the highest weight wins.
pub fn terms(query: &str) -> Vec<QueryTerm> {
    let mut out: Vec<QueryTerm> = Vec::new();
    let mut add = |folded: &str, weight: f32, written: bool| {
        let Some(term) = text::term(folded) else { return };
        match out.iter_mut().find(|t| t.term == term) {
            Some(known) => known.weight = known.weight.max(weight),
            None => out.push(QueryTerm { term, weight, written }),
        }
    };
    text::for_each_word(query, |_, _, word| add(word, 1.0, true));
    for expansion in lexicon::expand(query) {
        text::for_each_word(expansion.term, |_, _, word| add(word, expansion.weight, false));
    }
    out
}

/// The question without the citations it contains.
pub fn without_cites(query: &str, cites: &[Cite]) -> String {
    let mut out = String::with_capacity(query.len());
    let mut from = 0;
    for cite in cites {
        out.push_str(query.get(from..cite.start).unwrap_or_default());
        out.push(' ');
        from = cite.end.max(from);
    }
    out.push_str(query.get(from..).unwrap_or_default());
    out
}

/// What the data holds of a norm someone named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    /// Its text is held. `also`: other norms the same words can mean, less likely.
    Held { norm: u32, also: Vec<u32> },
    /// Several norms fit equally well, such as the same number from two ministries.
    Several(Vec<u32>),
    /// Known from a catalogue, without text.
    Known(u32),
    /// Not in the data at all.
    Absent(Vec<NormRef>),
}

pub fn id_of(norm: &NormRef) -> String {
    format!("pe:{}:{}", norm.0.slug(), norm.1)
}

/// `id` itself, its dated namesakes (`id:2001-04-10`) and, for a decree cited without its ministry, every one
/// that completes the number (`003-2013` to `003-2013-jus`).
fn completions(tables: &Tables, id: &str) -> Vec<u32> {
    const MANY: usize = 12;
    let mut out = Vec::new();
    let mut stream = tables.ids().search(Str::new(id).starts_with()).into_stream();
    while let Some((key, number)) = stream.next() {
        let rest = &key[id.len()..];
        // `pe:ley:2973` must not reach `pe:ley:29733`.
        if matches!(rest.first(), None | Some(b':') | Some(b'-')) {
            out.push(number as u32);
        }
        if out.len() == MANY {
            break;
        }
    }
    out
}

pub fn named(tables: &Tables, cite: &Cite) -> Result<Named, DataError> {
    let mut known = None;
    let mut held: Vec<u32> = Vec::new();
    let mut several = None;
    for candidate in &cite.norms {
        let id = id_of(candidate);
        let mut fits = completions(tables, &id);
        if cite.regulation {
            fits = regulations(tables, &fits)?;
        }
        let mut with_text = Vec::new();
        for norm in fits {
            if tables.row(norm)?.have == Have::Text {
                with_text.push(norm);
            } else {
                known = known.or(Some(norm));
            }
        }
        if with_text.len() > 1 && held.is_empty() && several.is_none() {
            several = Some(with_text);
        } else {
            held.extend(with_text.into_iter().filter(|n| !held.contains(n)).collect::<Vec<_>>());
        }
    }
    if let Some(mut norms) = several {
        norms.extend(held);
        return Ok(Named::Several(norms));
    }
    if !held.is_empty() {
        let norm = held.remove(0);
        return Ok(Named::Held { norm, also: held });
    }
    Ok(known.map_or_else(|| Named::Absent(cite.norms.clone()), Named::Known))
}

/// The norms that regulate any of `norms`, newest first.
fn regulations(tables: &Tables, norms: &[u32]) -> Result<Vec<u32>, DataError> {
    let mut out: Vec<(Day, u32)> = Vec::new();
    for &norm in norms {
        for edge in tables.edges_to(norm)?.into_iter().filter(|e| e.relation == Relation::Regulates) {
            let row = tables.row(edge.from)?;
            if !out.contains(&(row.published, edge.from)) {
                out.push((row.published, edge.from));
            }
        }
    }
    out.sort_unstable_by(|a, b| b.cmp(a));
    Ok(out.into_iter().map(|(_, norm)| norm).collect())
}
