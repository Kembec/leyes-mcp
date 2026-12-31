//! Splits the text of a Peruvian norm into citable units without rewriting a byte: every unit is a
//! range of the input.

mod clean;
mod lines;
mod notes;
mod scan;
mod titles;

pub use clean::{html_to_text, pages_to_text};

use leyes_engine::model::{Label, LabelKind, Status, UnitKind};
use notes::{article_notes, Effect};
use scan::{Found, Scan};
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub range: Range<usize>,
    pub label: Label,
    pub kind: UnitKind,
    /// Book, section, title and chapter, joined by ` > `.
    pub context: String,
    /// The article's own title, inside `range`.
    pub heading: Option<Range<usize>>,
    /// `Unknown` unless a note in the text says otherwise.
    pub status: Status,
    /// The literal note that supports `status`; it may lie outside `range`.
    pub status_basis: Option<Range<usize>>,
    /// An earlier version of the article: `status_basis` is the note that replaced it.
    pub superseded: bool,
    /// The unit carries text quoted from the norm it amends.
    pub amends: bool,
}

/// Longest run of articles taken for a decree that only approves the body that follows.
const APPROVING_MAX: usize = 12;

pub fn segment(text: &str) -> Vec<Segment> {
    let Scan { mut found, end } = scan::scan(text);
    drop_index(&mut found);
    titles::move_titles_down(text, &mut found);
    let main = main_run(&found);
    let mut out = Vec::with_capacity(found.len() + 1);
    let first = found.first().map_or(end, |f| f.range.start);
    if !text[..first].trim().is_empty() {
        let kind = if found.is_empty() { UnitKind::Annex } else { UnitKind::Preamble };
        out.push(plain(0..first, kind));
    }
    let base = out.len();
    out.extend(found.iter().map(|f| Segment {
        range: f.range.clone(),
        label: f.label,
        kind: kind_of(f, main),
        context: f.context.clone(),
        heading: f.heading.clone(),
        status: if f.repealed { Status::Repealed } else { Status::Unknown },
        status_basis: f.repealed.then(|| f.range.clone()),
        superseded: false,
        amends: f.amends,
    }));
    apply_notes(text, &mut out[base..]);
    out
}

fn plain(range: Range<usize>, kind: UnitKind) -> Segment {
    Segment {
        range,
        label: Label::NONE,
        kind,
        context: String::new(),
        heading: None,
        status: Status::Unknown,
        status_basis: None,
        superseded: false,
        amends: false,
    }
}

fn kind_of(f: &Found, main: usize) -> UnitKind {
    if f.label == Label::NONE || f.run > main {
        UnitKind::Annex
    } else if f.run < main {
        UnitKind::ApprovingArticle
    } else if f.label.kind() == LabelKind::Provision {
        UnitKind::Provision
    } else {
        UnitKind::Article
    }
}

/// Articles per run of numbering.
fn run_sizes(found: &[Found]) -> Vec<usize> {
    let mut sizes = vec![0; found.last().map_or(0, |f| f.run + 1)];
    for f in found.iter().filter(|f| f.label.kind() == LabelKind::Arabic) {
        sizes[f.run] += 1;
    }
    sizes
}

/// The run people mean when they cite the norm: the longest, or the first when what precedes the
/// longest is itself too long to be an approving decree.
fn main_run(found: &[Found]) -> usize {
    let sizes = run_sizes(found);
    let longest = (0..sizes.len()).rev().max_by_key(|&i| sizes[i]).unwrap_or(0);
    (0..longest).find(|&i| sizes[i] > APPROVING_MAX).unwrap_or(longest)
}

/// A table of contents repeats every article header with no body: it is not the norm.
fn drop_index(found: &mut Vec<Found>) {
    let sizes = run_sizes(found);
    let index: Vec<bool> = (0..sizes.len())
        .map(|run| {
            let bytes: usize = found.iter().filter(|f| f.run == run).map(|f| f.range.len()).sum();
            sizes[run] >= 5
                && bytes / sizes[run] < 160
                && sizes[run + 1..].iter().any(|&later| later * 5 >= sizes[run] * 4)
        })
        .collect();
    found.retain(|f| !index[f.run]);
}

fn apply_notes(text: &str, units: &mut [Segment]) {
    // Note of the previous unit that announced this one's text.
    let mut announced: Option<Range<usize>> = None;
    for i in 0..units.len() {
        let incoming = announced.take();
        if units[i].label == Label::NONE || units[i].status == Status::Repealed {
            continue;
        }
        let notes = article_notes(text, units[i].range.clone());
        let replaced = units
            .get(i + 1)
            .is_some_and(|next| next.label == units[i].label && next.kind == units[i].kind);
        let last = notes.last();
        let own = notes.iter().rfind(|n| !n.announces);
        if let Some(note) = last.filter(|n| n.announces) {
            announced = Some(note.range.clone());
        }
        let unit = &mut units[i];
        if replaced && last.is_some() {
            unit.superseded = true;
            // The enum has no "superseded"; what matters is that this wording is not in force.
            unit.status = Status::Repealed;
            unit.status_basis = last.map(|n| n.range.clone());
        } else if let Some(note) = own {
            let repealed = note.effect == Effect::Repealed;
            unit.status = if repealed { Status::Repealed } else { Status::InForce };
            unit.status_basis = Some(note.range.clone());
        } else if incoming.is_some() {
            unit.status = Status::InForce;
            unit.status_basis = incoming;
        }
    }
}
