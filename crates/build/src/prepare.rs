//! From a merged norm to its cleaned text, its units and the terms of each unit. No shared state: runs in parallel.

use crate::legalize;
use crate::record::{Candidate, Merged, TextAt};
use crate::relations::{self, Said};
use anyhow::{Context, Result};
use leyes_engine::layout::{Field, FieldCounts};
use leyes_engine::model::{Status, UnitKind};
use leyes_engine::text::{for_each_word, term};
use leyes_segment::{pages_to_text, segment, Segment};
use std::collections::BTreeMap;
use std::fs;

/// Terms of a unit, counted per field.
#[derive(Default)]
pub struct Terms {
    pub counts: BTreeMap<String, FieldCounts>,
    pub lengths: FieldCounts,
}

impl Terms {
    fn add(&mut self, field: Field, text: &str) {
        for_each_word(text, |_, _, word| {
            if let Some(term) = term(word) {
                self.counts.entry(term).or_default()[field as usize] += 1.0;
                self.lengths[field as usize] += 1.0;
            }
        });
    }
}

pub struct Prepared {
    pub segment: Segment,
    pub terms: Terms,
    pub said: Vec<Said>,
}

/// The text of one source of the norm, with its units in reading order.
pub struct Volume {
    pub text: String,
    pub units: Vec<Prepared>,
}

/// One volume per source that holds part of the preferred text.
pub fn volumes(norm: &Merged) -> Result<Vec<Volume>> {
    norm.candidates[..norm.volumes].iter().map(|c| volume(c, title(norm))).collect()
}

/// The first title that any source gives.
pub fn title(norm: &Merged) -> &str {
    norm.candidates.iter().map(|c| c.title.as_str()).find(|t| !t.is_empty()).unwrap_or_default()
}

/// Budget, balance and debt laws rule for one fiscal year and repeat each other every year.
pub fn yearly(title: &str) -> bool {
    let title = title.to_lowercase().replace('ñ', "n");
    title.contains("para el ano fiscal") || title.contains("del ano fiscal")
}

fn volume(candidate: &Candidate, title: &str) -> Result<Volume> {
    let text = load(candidate)?;
    let units = segment(&text)
        .into_iter()
        .filter_map(|mut s| {
            let raw = &text[s.range.clone()];
            s.range.start += raw.len() - raw.trim_start().len();
            s.range.end = s.range.start + raw.trim().len();
            (!s.range.is_empty()).then(|| {
                settle(&mut s, candidate);
                Prepared { terms: terms(&text, &s, title), said: relations::read(&text, &s), segment: s }
            })
        })
        .collect();
    Ok(Volume { text, units })
}

pub fn load(candidate: &Candidate) -> Result<String> {
    Ok(match &candidate.text {
        TextAt::None => String::new(),
        TextAt::Packed(bytes) => String::from_utf8(zstd::decode_all(bytes.as_slice())?)?,
        TextAt::Legalize { path, third_party } => {
            let file = fs::read_to_string(path).with_context(|| path.display().to_string())?;
            legalize::body(&file, *third_party)
        }
        TextAt::ElPeruano { path, part } => {
            let file = fs::read(path).with_context(|| path.display().to_string())?;
            let text = pages_to_text(&String::from_utf8_lossy(&file));
            match part {
                Some((from, to)) => text.get(*from..*to).context("the part is outside the text")?.to_string(),
                None => text,
            }
        }
    })
}

/// Status of the unit when no note of the text gives one, and the place of an older wording.
fn settle(segment: &mut Segment, candidate: &Candidate) {
    if segment.superseded {
        // A citation takes the first unit by kind: the wording in force has to come before the older one.
        segment.kind = UnitKind::Annex;
        return;
    }
    let own = matches!(segment.kind, UnitKind::Article | UnitKind::ApprovingArticle | UnitKind::Provision);
    let updated = matches!(candidate.text, TextAt::ElPeruano { .. }) && candidate.status == Status::InForce;
    if segment.status == Status::Unknown && own && updated {
        segment.status = Status::InForce;
    }
}

fn terms(text: &str, segment: &Segment, title: &str) -> Terms {
    let mut out = Terms::default();
    let range = segment.range.clone();
    match segment.heading.clone().filter(|h| h.start >= range.start && h.end <= range.end) {
        Some(heading) => {
            out.add(Field::Text, &text[range.start..heading.start]);
            out.add(Field::Heading, &text[heading.clone()]);
            out.add(Field::Text, &text[heading.end..range.end]);
        }
        None => out.add(Field::Text, &text[range]),
    }
    out.add(Field::Context, &segment.context);
    out.add(Field::Title, title);
    out
}
