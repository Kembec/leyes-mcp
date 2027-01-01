//! Writes the data file: texts first, then the tables that point into them.

use crate::identity;
use crate::prepare::{self, Prepared, Volume};
use crate::record::{Merged, TextAt};
use crate::relations::Said;
use crate::report::Report;
use anyhow::{Context, Result};
use leyes_engine::container::{train_dictionary, DataWriter, Section};
use leyes_engine::layout::{self, impact, FieldCounts};
use leyes_engine::model::{format_day, ymd, Day, Edge, Have, Meta, Norm, Rank, Relation, Source, Status, Unit, NO_DATE};
use leyes_engine::postings::PostingsBuilder;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Norms prepared at once: bounds the texts in memory.
const CHUNK: usize = 32;
/// Postings kept in memory before they are sorted to disk (12 bytes each).
const POSTINGS: usize = 16 << 20;
/// Norms read beforehand to learn the averages and the dictionary.
const SAMPLE: usize = 1200;
const SAMPLE_BYTES: usize = 4096;
const SAMPLE_PIECES: usize = 6;
const DICTIONARY: usize = 112 << 10;

struct Learned {
    averages: FieldCounts,
    dictionary: Vec<u8>,
}

/// Averages and dictionary out of norms spread evenly over the corpus.
fn learn(norms: &[Merged]) -> Result<Learned> {
    let chosen: Vec<&Merged> = norms.iter().filter(|n| n.candidates[0].have == Have::Text).collect();
    let chosen: Vec<&Merged> = chosen.iter().step_by(chosen.len().div_ceil(SAMPLE).max(1)).copied().collect();
    let mut sums = [0f64; 4];
    let mut units = 0f64;
    let mut samples: Vec<String> = Vec::new();
    for chunk in chosen.chunks(CHUNK) {
        let read: Vec<_> = chunk
            .par_iter()
            .map(|norm| {
                let volumes = prepare::volumes(norm)?;
                let mut lengths = [0f64; 4];
                let prepared = volumes.iter().flat_map(|v| &v.units);
                prepared.for_each(|u| (0..4).for_each(|i| lengths[i] += f64::from(u.terms.lengths[i])));
                let count = volumes.iter().map(|v| v.units.len()).sum::<usize>();
                anyhow::Ok((lengths, count, volumes.iter().flat_map(|v| pieces(&v.text)).collect::<Vec<_>>()))
            })
            .collect::<Result<_>>()?;
        for (lengths, count, texts) in read {
            (0..4).for_each(|i| sums[i] += lengths[i]);
            units += count as f64;
            samples.extend(texts);
        }
    }
    let samples: Vec<&str> = samples.iter().map(String::as_str).collect();
    Ok(Learned {
        averages: sums.map(|sum| (sum / units.max(1.0)) as f32),
        dictionary: train_dictionary(&samples, DICTIONARY),
    })
}

fn pieces(text: &str) -> Vec<String> {
    let step = (text.len() / SAMPLE_PIECES).max(SAMPLE_BYTES);
    let floor = |mut at: usize| {
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    (0..text.len())
        .step_by(step)
        .take(SAMPLE_PIECES)
        .map(|at| text[floor(at)..floor((at + SAMPLE_BYTES).min(text.len()))].to_string())
        .collect()
}

/// Units and contexts of the whole file, growing norm by norm.
struct Tables {
    units: Vec<Unit>,
    contexts: Vec<String>,
    context_numbers: HashMap<String, u32>,
    postings: PostingsBuilder,
    averages: FieldCounts,
    /// Norm number of every id.
    numbers: HashMap<String, u32>,
    edges: Vec<Edge>,
    /// The norm being read rules for one fiscal year.
    yearly: bool,
    /// Norm, the one that repeals all of it, and where it says so.
    repeals: Vec<Edge>,
}

impl Tables {
    fn context(&mut self, context: String) -> Result<u32> {
        if let Some(number) = self.context_numbers.get(&context) {
            return Ok(*number);
        }
        let number = u32::try_from(self.contexts.len())?;
        self.contexts.push(context.clone());
        self.context_numbers.insert(context, number);
        Ok(number)
    }

    fn push(&mut self, norm: u32, source: u8, base: u64, prepared: Prepared) -> Result<()> {
        let Prepared { segment, terms, said } = prepared;
        let number = u32::try_from(self.units.len())?;
        for (term, counts) in &terms.counts {
            self.postings.add(number, term, impact(counts, &terms.lengths, &self.averages))?;
        }
        for said in said {
            self.relate(norm, number, base, said)?;
        }
        let context = self.context(segment.context)?;
        self.units.push(Unit {
            at: base + segment.range.start as u64,
            len: u32::try_from(segment.range.len())?,
            norm,
            label: segment.label,
            context,
            kind: segment.kind,
            status: segment.status,
            source,
            flags: if segment.amends { Unit::AMENDS } else { 0 } | if self.yearly { Unit::YEARLY } else { 0 },
        });
        Ok(())
    }

    fn relate(&mut self, norm: u32, unit: u32, base: u64, said: Said) -> Result<()> {
        let id = |(rank, number): &(Rank, String)| identity::id("pe", *rank, number);
        let Some(&other) = said.norms.iter().find_map(|n| self.numbers.get(&id(n))) else { return Ok(()) };
        if other == norm {
            return Ok(());
        }
        let (from, to) = if said.received { (other, norm) } else { (norm, other) };
        let edge = Edge {
            from,
            to,
            to_label: said.label,
            unit,
            evidence_at: base + said.evidence.start as u64,
            evidence_len: u16::try_from(said.evidence.len())?,
            relation: said.relation,
        };
        if said.total && edge.relation == Relation::Repeals {
            self.repeals.push(edge);
        }
        self.edges.push(edge);
        Ok(())
    }
}

/// Only a law changes the Constitution: anything else that seems to was read wrong, and only names it.
fn keep_the_constitution(norms: &[Norm], edges: &mut [Edge]) {
    for edge in edges {
        let [by, target] = [edge.from, edge.to].map(|n| norms[n as usize].rank);
        if target == Rank::Const && !matches!(by, Rank::Const | Rank::Ley | Rank::LeyOrg) {
            edge.relation = Relation::Cites;
        }
    }
}

/// Whether `a` was issued after `b`, or the same day: by date, or by the year or the order of their numbers when a
/// source gives no date. `None` when nothing tells.
fn not_older(a: &Norm, b: &Norm) -> Option<bool> {
    if a.published != NO_DATE && b.published != NO_DATE {
        return Some(a.published >= b.published);
    }
    let law = |n: &Norm| (n.rank.slug() == Rank::Ley.slug() || n.rank == Rank::LeyOrg).then(|| n.number.parse::<u32>().ok());
    if let (Some(Some(a)), Some(Some(b))) = (law(a), law(b)) {
        return Some(a >= b);
    }
    // The year alone does not order two norms of the same year.
    Some(year(a)? > year(b)?)
}

fn year(norm: &Norm) -> Option<i32> {
    if norm.published != NO_DATE {
        return Some(ymd(norm.published).0);
    }
    let part = norm.number.split('-').nth(1)?;
    let n: i32 = part.parse().ok()?;
    match part.len() {
        4 if (1900..2100).contains(&n) => Some(n),
        2 => Some(if n < 40 { 2000 } else { 1900 } + n),
        _ => None,
    }
}

/// A norm is repealed when a national norm, not older than it, ends it without reservations. An official
/// updated edition weighs more than a repeal read by a program.
fn apply_repeals(norms: &mut [Norm], repeals: &[Edge]) {
    for edge in repeals {
        let by = &norms[edge.from as usize];
        let national = by.jurisdiction == "pe";
        let target = &norms[edge.to as usize];
        // A norm does not end one above it: such a sentence was read wrong, or tells what another did.
        let able = by.rank.level() <= target.rank.level();
        let later = able && not_older(by, target) == Some(true);
        let basis = format!("Derogada por {} {} ({}).", by.rank.label(), by.number, by.id);
        let target = &mut norms[edge.to as usize];
        if national && later && target.status == Status::Unknown {
            target.status = Status::Repealed;
            target.status_basis = basis;
        }
    }
}

pub fn write(target: &Path, merged: Vec<Merged>, denominators: Vec<String>, report: &mut Report) -> Result<()> {
    let learned = learn(&merged)?;
    let directory = target.parent().context("the output has no directory")?;
    let mut writer = DataWriter::create(target, learned.dictionary)?;
    let mut tables = Tables {
        units: Vec::new(),
        contexts: vec![String::new()],
        context_numbers: HashMap::from([(String::new(), 0)]),
        postings: PostingsBuilder::new(directory, POSTINGS),
        averages: learned.averages,
        numbers: merged.iter().zip(0..).map(|(m, i)| (m.candidates[0].id.clone(), i)).collect(),
        edges: Vec::new(),
        yearly: false,
        repeals: Vec::new(),
    };
    let mut norms: Vec<Norm> = Vec::with_capacity(merged.len());
    let mut spans = Vec::with_capacity(merged.len());
    // The text sections must exist even when no norm has text.
    writer.push_text("\n")?;
    for chunk in merged.chunks(CHUNK) {
        let ready: Vec<Vec<Volume>> = chunk.par_iter().map(prepare::volumes).collect::<Result<_>>()?;
        for (norm, volumes) in chunk.iter().zip(ready) {
            let number = u32::try_from(norms.len())?;
            let first = tables.units.len();
            tables.yearly = prepare::yearly(prepare::title(norm));
            for (volume, source) in volumes.into_iter().zip(0u8..) {
                let base = writer.push_text(&volume.text)?;
                for unit in volume.units {
                    tables.push(number, source, base, unit)?;
                }
            }
            let record = facts(norm, tables.units.len() > first);
            spans.push(first..tables.units.len());
            norms.push(record);
        }
    }
    let Tables { units, contexts, postings, mut edges, repeals, .. } = tables;
    apply_repeals(&mut norms, &repeals);
    for (norm, span) in norms.iter().zip(spans) {
        report.norm(norm, &units[span]);
    }
    keep_the_constitution(&norms, &mut edges);
    edges.iter().for_each(|e| report.edge(e.relation));
    let mut places = Vec::with_capacity(norms.len() + 1);
    for norm in &norms {
        places.push(writer.push_packed(&layout::encode_norm(norm)?)?);
    }
    places.push(writer.push_packed(&[])?);
    let stats = postings.finish(&mut writer)?;
    let (forward, back) = layout::encode_edges(u32::try_from(norms.len())?, &mut edges)?;
    let meta = Meta {
        corpus: corpus(&norms),
        cut: cut(&norms),
        built: format_day(today()?),
        norms: u32::try_from(norms.len())?,
        units: u32::try_from(units.len())?,
        edges: u32::try_from(edges.len())?,
        terms: u32::try_from(stats.terms)?,
        official_denominators: denominators,
        coverage: report.coverage(),
    };
    for (section, bytes) in [
        (Section::Meta, layout::encode_meta(&meta)?),
        (Section::Norms, layout::encode_norms(&norms, &units, &places)?),
        (Section::NormIndex, layout::encode_norm_index(&norms)?),
        (Section::Units, layout::encode_units(&units)),
        (Section::Contexts, layout::encode_contexts(&contexts)?),
        (Section::Citations, layout::encode_citations(&units)?),
        (Section::Edges, forward),
        (Section::EdgesByTarget, back),
    ] {
        writer.begin(section)?;
        writer.write_all(&bytes)?;
    }
    writer.finish()?;
    report.terms = stats.terms;
    report.postings = stats.postings;
    Ok(())
}

/// The record of a norm out of all its candidates: the preferred one leads and the others fill what it lacks.
fn facts(norm: &Merged, has_units: bool) -> Norm {
    let all = &norm.candidates;
    let first = &all[0];
    let with_status = all.iter().find(|c| c.status != Status::Unknown);
    let mut notes: Vec<String> = Vec::new();
    // Without any text every source counts: one may say where to read it.
    let telling = if matches!(first.text, TextAt::None) { all.len() } else { norm.volumes };
    for note in all[..telling].iter().flat_map(|c| &c.notes) {
        if !notes.contains(note) {
            notes.push(note.clone());
        }
    }
    let have = match all.iter().map(|c| c.have).min().unwrap_or(Have::Missing) {
        Have::Text if !has_units => Have::Metadata,
        have => have,
    };
    Norm {
        id: first.id.clone(),
        rank: first.rank,
        number: first.number.clone(),
        title: prepare::title(norm).to_string(),
        issuer: all.iter().map(|c| &c.issuer).find(|i| !i.is_empty()).cloned().unwrap_or_default(),
        jurisdiction: first.jurisdiction.clone(),
        published: all.iter().map(|c| c.published).find(|d| *d != NO_DATE).unwrap_or(NO_DATE),
        status: with_status.map_or(Status::Unknown, |c| c.status),
        status_basis: with_status.map(|c| c.status_basis.clone()).unwrap_or_default(),
        have,
        sources: all.iter().map(|c| c.source.clone()).collect::<Vec<Source>>(),
        notes,
    }
}

fn corpus(norms: &[Norm]) -> Vec<String> {
    let names: BTreeSet<&str> = norms.iter().flat_map(|n| &n.sources).map(|s| s.name.as_str()).collect();
    names.into_iter().map(String::from).collect()
}

fn cut(norms: &[Norm]) -> String {
    let days = norms.iter().flat_map(|n| &n.sources).map(|s| s.retrieved).filter(|d| *d != NO_DATE);
    format_day(days.max().unwrap_or(NO_DATE))
}

fn today() -> Result<Day> {
    Ok(Day::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() / 86_400)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(rank: Rank, number: &str, published: Day) -> Norm {
        Norm {
            id: format!("pe:{}:{number}", rank.slug()),
            rank,
            number: number.into(),
            title: String::new(),
            issuer: String::new(),
            jurisdiction: "pe".into(),
            published,
            status: Status::Unknown,
            status_basis: String::new(),
            have: Have::Text,
            sources: Vec::new(),
            notes: Vec::new(),
        }
    }

    #[test]
    fn a_norm_without_text_keeps_what_every_source_says_of_it() {
        let mut listed = crate::record::tests::candidate("pe:dleg:854", "a");
        listed.text = TextAt::None;
        let mut withheld = crate::record::tests::candidate("pe:dleg:854", "b");
        withheld.text = TextAt::None;
        withheld.notes = vec!["Léelo en otro decreto.".into()];
        let merged = crate::record::merge(vec![withheld.clone(), listed]);
        assert_eq!(facts(&merged[0], false).notes, withheld.notes);
    }

    #[test]
    fn the_order_of_two_norms_comes_from_dates_or_from_their_numbers() {
        let undated = norm(Rank::Ds, "006-2026-jus", NO_DATE);
        let dated = norm(Rank::Ds, "004-2019-jus", 17_920);
        assert_eq!(not_older(&undated, &dated), Some(true));
        assert_eq!(not_older(&dated, &undated), Some(false));
        let (old, new) = (norm(Rank::Ley, "26850", NO_DATE), norm(Rank::Ley, "30225", NO_DATE));
        assert_eq!((not_older(&new, &old), not_older(&old, &new)), (Some(true), Some(false)));
        assert_eq!(not_older(&norm(Rank::Ds, "010-93-jus", NO_DATE), &undated), Some(false));
        assert_eq!(not_older(&old, &undated), None);
    }

    fn edge(from: u32, to: u32) -> Edge {
        Edge {
            from,
            to,
            to_label: leyes_engine::model::Label::NONE,
            unit: 0,
            evidence_at: 0,
            evidence_len: 0,
            relation: Relation::Repeals,
        }
    }

    #[test]
    fn only_a_law_changes_the_constitution() {
        let norms = [
            norm(Rank::Const, "1993", NO_DATE),
            norm(Rank::Ds, "001-2026-produce", NO_DATE),
            norm(Rank::Ley, "31988", NO_DATE),
        ];
        let mut edges = [edge(1, 0), edge(2, 0), edge(1, 2)];
        keep_the_constitution(&norms, &mut edges);
        assert_eq!(edges.map(|e| e.relation), [Relation::Cites, Relation::Repeals, Relation::Repeals]);
    }

    #[test]
    fn a_repeal_without_dates_still_counts() {
        let mut norms = [norm(Rank::Ds, "004-2019-jus", NO_DATE), norm(Rank::Ds, "006-2026-jus", NO_DATE)];
        apply_repeals(&mut norms, &[edge(1, 0), edge(0, 1)]);
        assert_eq!(norms.map(|n| n.status), [Status::Repealed, Status::Unknown]);
    }
}
