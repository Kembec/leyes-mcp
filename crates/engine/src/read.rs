//! From a citation to the exact text it names, or to the reason there is none.

use crate::answer::{NormBrief, NotServed, Passage, ReadAnswer, Reading};
use crate::authority::status_of;
use crate::citation::Cite;
use crate::container::DataError;
use crate::engine::{cite_of, cites, describe, first_distinct, Engine, MOST_CITES};
use crate::model::{Label, Relation, Unit};

/// Part of the text to give back, in bytes from its start.
#[derive(Debug, Clone, Copy)]
pub struct Range {
    pub offset: usize,
    pub limit: usize,
}

impl Default for Range {
    fn default() -> Self {
        Range { offset: 0, limit: 6000 }
    }
}

const LISTED_ARTICLES: usize = 400;
const LISTED_CHANGES: usize = 8;

impl Engine {
    pub fn read(&self, citation: &str, range: Range) -> Result<ReadAnswer, DataError> {
        let mut answer = ReadAnswer { readings: Vec::new(), unserved: Vec::new(), cut: self.meta.cut.clone() };
        let (cites, more) = first_distinct(cites(citation));
        // The limit is for the whole answer, not for each citation in it.
        let mut left = range.limit;
        if cites.is_empty() {
            answer.unserved.push(NotServed::NotUnderstood { citation: citation.trim().to_string() });
        }
        for cite in &cites {
            if left == 0 {
                answer.unserved.push(NotServed::TooMany { read: answer.readings.len() });
                break;
            }
            let written = citation.get(cite.start..cite.end).unwrap_or(citation);
            match self.resolve(cite, written)? {
                Err(reason) => answer.unserved.push(reason),
                Ok((norm, also)) => {
                    let (units, mut notes) = self.units_named(norm, cite)?;
                    if units.len() < cite.articles.len() || units.is_empty() {
                        answer.unserved.push(self.no_such_article(norm, cite, written)?);
                    }
                    if !also.is_empty() {
                        let names: Vec<String> = self.briefs(&also)?.into_iter().map(|b| b.name).collect();
                        notes.push(format!("La cita también puede referirse a: {}.", names.join(", ")));
                    }
                    if !units.is_empty() {
                        let reading = self.reading(norm, &units, cite, Range { limit: left, ..range }, notes)?;
                        left = left.saturating_sub(reading.passages.iter().map(|p| p.text.len()).sum());
                        answer.readings.push(reading);
                    }
                }
            }
        }
        if more && !matches!(answer.unserved.last(), Some(NotServed::TooMany { .. })) {
            answer.unserved.push(NotServed::TooMany { read: MOST_CITES });
        }
        Ok(answer)
    }

    /// Units a citation names inside a norm: its articles, or all of the preferred text.
    fn units_named(&self, norm: u32, cite: &Cite) -> Result<(Vec<Unit>, Vec<String>), DataError> {
        let mut notes = Vec::new();
        let mut out = Vec::new();
        if cite.articles.is_empty() {
            for number in self.tables.units_of(norm)? {
                out.push(self.tables.unit(number)?);
            }
            let preferred = out.iter().map(|u| u.source).min();
            out.retain(|u| Some(u.source) == preferred);
            return Ok((out, notes));
        }
        for label in &cite.articles {
            let units: Vec<Unit> =
                self.tables.units_cited(norm, *label)?.into_iter().map(|n| self.tables.unit(n)).collect::<Result<_, _>>()?;
            let Some(first) = units.first() else { continue };
            // Same source and kind twice: the text itself repeats the number, and only the reader can tell.
            let same = units.iter().filter(|u| (u.source, u.kind) == (first.source, first.kind));
            let before = out.len();
            out.extend(same.copied());
            if out.len() - before > 1 {
                notes.push(format!("La norma tiene más de un texto numerado {}: van todos.", label.cite()));
            } else if units.iter().any(|u| u.kind != first.kind) {
                notes.push(format!("El decreto que aprueba la norma tiene su propio {}; no es este.", label.cite()));
            }
        }
        Ok((out, notes))
    }

    fn reading(
        &self,
        number: u32,
        units: &[Unit],
        cite: &Cite,
        range: Range,
        notes: Vec<String>,
    ) -> Result<Reading, DataError> {
        let norm = self.tables.norm(number)?;
        let length: usize = units.iter().map(|u| u.len as usize).sum();
        let stop = range.offset.saturating_add(range.limit.max(200)).min(length);
        let mut passages = Vec::new();
        let mut base = 0;
        let mut reached = range.offset.min(length);
        for unit in units {
            let (from, to) = (range.offset.max(base), stop.min(base + unit.len as usize));
            if from < to {
                let text = self.tables.text(unit.at, unit.len)?;
                let start = text.floor_char_boundary(from - base);
                let end = text.floor_char_boundary(to - base);
                reached = base + end;
                passages.push(Passage {
                    citation: cite_of(&norm, unit.label),
                    context: self.tables.context(unit.context)?,
                    status: status_of(norm.status, unit.status).slug(),
                    text: text[start..end].to_string(),
                    offset: start,
                    length: text.len(),
                });
            }
            base += unit.len as usize;
        }
        let first = &units[0];
        let part = [("numeral", &cite.numeral), ("inciso", &cite.inciso), ("literal", &cite.literal)]
            .into_iter()
            .filter_map(|(name, value)| value.as_ref().map(|v| format!("{name} {v}")))
            .collect::<Vec<_>>();
        // One unit speaks with its own status; several, with that of the norm.
        let status = if units.len() == 1 { first.status } else { norm.status };
        Ok(Reading {
            norm: describe(&norm, first.source, status),
            passages,
            next_offset: (reached < length).then_some(reached),
            length,
            part: (!part.is_empty()).then(|| part.join(", ")),
            changed_by: self.changes(number, &cite.articles)?,
            notes,
        })
    }

    /// Norms that modify, repeal or add to `norm`, or to those articles of it, newest first.
    fn changes(&self, norm: u32, articles: &[Label]) -> Result<Vec<NormBrief>, DataError> {
        let mut norms = Vec::new();
        for edge in self.tables.edges_to(norm)? {
            let acts = matches!(edge.relation, Relation::Modifies | Relation::Repeals | Relation::Incorporates);
            let here = articles.is_empty() || edge.to_label == Label::NONE || articles.contains(&edge.to_label);
            if acts && here && edge.from != norm {
                norms.push((self.tables.row(edge.from)?.published, edge.from));
            }
        }
        norms.sort_unstable_by(|a, b| b.cmp(a));
        norms.dedup();
        norms.into_iter().take(LISTED_CHANGES).map(|(_, n)| self.brief(n)).collect()
    }

    /// Says which of the articles cited are not there, and what the norm does have.
    pub(crate) fn no_such_article(&self, number: u32, cite: &Cite, written: &str) -> Result<NotServed, DataError> {
        let norm = self.tables.norm(number)?;
        let mut absent = Vec::new();
        for label in &cite.articles {
            if self.tables.units_cited(number, *label)?.is_empty() {
                absent.push(*label);
            }
        }
        let mut labels = Vec::new();
        for unit in self.tables.units_of(number)? {
            let label = self.tables.unit(unit)?.label;
            if label != Label::NONE {
                labels.push(label);
            }
        }
        labels.sort_unstable();
        labels.dedup();
        let mut also_in = Vec::new();
        for id in cite.norms.iter().map(crate::query::id_of) {
            if let Some(other) = self.tables.norm_number(&id).filter(|n| *n != number) {
                if absent.iter().any(|l| self.tables.units_cited(other, *l).is_ok_and(|u| !u.is_empty())) {
                    also_in.push(self.brief(other)?);
                }
            }
        }
        Ok(NotServed::NoSuchArticle {
            citation: written.trim().to_string(),
            article: absent.iter().map(|l| l.cite()).collect::<Vec<_>>().join(", "),
            articles: spans(&labels),
            norm: Box::new(describe(&norm, 0, norm.status)),
            also_in,
        })
    }
}

/// "1-12", "14", "108-B": consecutive plain numbers joined.
fn spans(labels: &[Label]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < labels.len() && out.len() < LISTED_ARTICLES {
        let mut j = i;
        while j + 1 < labels.len() && next_to(labels[j], labels[j + 1]) {
            j += 1;
        }
        out.push(if j > i { format!("{} a {}", labels[i].short(), labels[j].short()) } else { labels[i].short() });
        i = j + 1;
    }
    out
}

fn next_to(a: Label, b: Label) -> bool {
    a.suffix().is_none()
        && b.suffix().is_none()
        && (a.kind(), a.group()) == (b.kind(), b.group())
        && a.number() + 1 == b.number()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn article_spans_break_at_gaps_and_suffixes() {
        let labels = [
            Label::arabic(1, None),
            Label::arabic(2, None),
            Label::arabic(3, None),
            Label::arabic(3, Some('A')),
            Label::arabic(9, None),
        ];
        assert_eq!(spans(&labels), ["1 a 3", "3-A", "9"]);
    }
}
