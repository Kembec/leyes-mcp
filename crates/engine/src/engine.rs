//! An open data file ready to answer, and what every answer needs to say about a norm.

use std::path::Path;

use crate::answer::{CoverageAnswer, CoverageLine, NormBrief, NormInfo, NotServed};
use crate::authority::status_of;
use crate::citation::{self, Cite};
use crate::container::{DataError, DataFile};
use crate::layout::Tables;
use crate::lexicon;
use crate::model::{format_day, ymd, Day, Have, Label, Meta, Norm, Rank, Relation, Status, TextQuality, NO_DATE};
use crate::postings::Postings;
use crate::query::{id_of, named, Filters, Named};

/// Citations answered in one call: each costs a lookup, and a text can hold hundreds.
pub(crate) const MOST_CITES: usize = 8;

/// The first [`MOST_CITES`] citations without repeats, and whether any was left out.
pub(crate) fn first_distinct(cites: Vec<Cite>) -> (Vec<Cite>, bool) {
    let mut out: Vec<Cite> = Vec::new();
    for cite in cites {
        let same = |c: &Cite| Cite { start: 0, end: 0, ..c.clone() } == Cite { start: 0, end: 0, ..cite.clone() };
        if out.iter().any(same) {
            continue;
        }
        if out.len() == MOST_CITES {
            return (out, true);
        }
        out.push(cite);
    }
    (out, false)
}

pub struct Engine {
    pub(crate) tables: Tables,
    pub(crate) postings: Postings,
    pub(crate) meta: Meta,
}

fn known_day(day: Day) -> Option<String> {
    (day != NO_DATE).then(|| format_day(day))
}

fn filled(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

pub(crate) fn name_of(norm: &Norm) -> String {
    format!("{} {}", norm.rank.label(), norm.number)
}

pub(crate) fn cite_of(norm: &Norm, label: Label) -> String {
    if label == Label::NONE {
        name_of(norm)
    } else {
        format!("{}, {}", name_of(norm), label.cite())
    }
}

/// Facts about `norm` as the text of `source` gives it, for a unit whose own status is `unit`.
pub(crate) fn describe(norm: &Norm, source: u8, unit: Status) -> NormInfo {
    let origin = norm.sources.get(usize::from(source)).or(norm.sources.first());
    let status = status_of(norm.status, unit);
    let mut warnings = Vec::new();
    match status {
        Status::InForce => {}
        Status::Unknown => warnings.push("No consta si sigue vigente.".to_string()),
        Status::Repealed => warnings.push("Ya no está vigente.".to_string()),
    }
    match origin.and_then(|o| o.consolidated) {
        Some(true) => {}
        Some(false) => warnings.push("Texto como se publicó: puede tener modificaciones posteriores.".into()),
        None => warnings.push("No consta si el texto incluye las modificaciones posteriores.".into()),
    }
    if origin.is_some_and(|o| o.quality == TextQuality::Ocr) {
        warnings.push("Texto leído de una imagen: puede tener erratas.".into());
    }
    warnings.extend(norm.notes.iter().cloned());
    NormInfo {
        id: norm.id.clone(),
        name: name_of(norm),
        title: norm.title.clone(),
        issuer: norm.issuer.clone(),
        rank: norm.rank.slug(),
        jurisdiction: norm.jurisdiction.clone(),
        published: known_day(norm.published),
        status: status.slug(),
        status_basis: filled(&norm.status_basis),
        consolidated: origin.and_then(|o| o.consolidated),
        source: origin.map(|o| o.name.clone()).unwrap_or_default(),
        source_url: origin.map(|o| o.url.clone()).unwrap_or_default(),
        source_updated: origin.and_then(|o| known_day(o.updated)),
        text_quality: origin.map_or(TextQuality::None, |o| o.quality).slug(),
        warnings,
    }
}

/// Citations in `text`, or the id of a norm followed by an optional article.
pub(crate) fn cites(text: &str) -> Vec<Cite> {
    let trimmed = text.trim();
    if trimmed.starts_with("pe:") {
        let id = trimmed.split(|c: char| !(c.is_ascii_alphanumeric() || "-:_".contains(c))).next().unwrap_or_default();
        let id = id.trim_end_matches([':', '-', '_']);
        let rest = &trimmed[id.len()..];
        if let Some(norm) = lexicon::parse_id(id) {
            // Only what follows at once belongs to the id; the other words are part of the question.
            let from = text.len() - text.trim_start().len() + trimmed.len() - rest.len();
            let mut after = citation::parse(rest);
            let own = after.first().is_some_and(|c| {
                let between = rest[..c.start].split(|c: char| !c.is_alphanumeric());
                c.norms.is_empty() && between.into_iter().all(|w| ["", "el", "los", "en", "su"].contains(&w))
            });
            let next = if own { after.remove(0) } else { Cite::default() };
            let mut out = vec![Cite { start: 0, end: from + next.end, norms: vec![norm], ..next }];
            out.extend(after.into_iter().map(|c| Cite { start: from + c.start, end: from + c.end, ..c }));
            return out;
        }
    }
    citation::parse(text)
}

impl Engine {
    pub fn open(path: &Path) -> Result<Self, DataError> {
        let file = DataFile::open(path)?;
        let tables = Tables::open(&file)?;
        let meta = tables.meta()?;
        Ok(Engine { postings: Postings::open(&file)?, tables, meta })
    }

    pub fn meta(&self) -> &Meta {
        &self.meta
    }

    pub(crate) fn brief(&self, norm: u32) -> Result<NormBrief, DataError> {
        let norm = self.tables.norm(norm)?;
        Ok(NormBrief {
            name: name_of(&norm),
            published: known_day(norm.published),
            status: norm.status.slug(),
            source_url: norm.sources.first().map(|s| s.url.clone()).unwrap_or_default(),
            id: norm.id,
            title: norm.title,
        })
    }

    pub(crate) fn briefs(&self, norms: &[u32]) -> Result<Vec<NormBrief>, DataError> {
        norms.iter().map(|n| self.brief(*n)).collect()
    }

    /// The national norm that ended all of `norm` and has not been ended itself; the newest of several.
    pub(crate) fn successor(&self, norm: u32) -> Result<Option<u32>, DataError> {
        if self.tables.row(norm)?.status != Status::Repealed {
            return Ok(None);
        }
        let mut newest: Option<(Day, u32)> = None;
        for edge in self.tables.edges_to(norm)? {
            if edge.relation == Relation::Repeals && edge.to_label == Label::NONE && edge.from != norm {
                let row = self.tables.row(edge.from)?;
                let known = (row.published, edge.from);
                let rules = row.status != Status::Repealed && row.jurisdiction == 0;
                if rules && row.have == Have::Text && newest.is_none_or(|n| known > n) {
                    newest = Some(known);
                }
            }
        }
        Ok(newest.map(|(_, norm)| norm))
    }

    /// The norm a citation means, or why it cannot be served. The list holds other, less likely, norms.
    pub(crate) fn resolve(&self, cite: &Cite, written: &str) -> Result<Result<(u32, Vec<u32>), NotServed>, DataError> {
        let citation = written.trim().to_string();
        if cite.norms.is_empty() {
            return Ok(Err(NotServed::NormNotNamed { citation }));
        }
        Ok(match named(&self.tables, cite)? {
            Named::Held { norm, also } => Ok((norm, also)),
            Named::Several(norms) => Err(NotServed::Ambiguous { citation, candidates: self.briefs(&norms)? }),
            Named::Known(norm) => {
                let notes = self.tables.norm(norm)?.notes;
                Err(NotServed::TextNotHeld { citation, norm: self.brief(norm)?, notes })
            }
            Named::Absent(names) => {
                let prefix = if cite.regulation { "reglamento de " } else { "" };
                let names = names.iter().map(|n| format!("{prefix}{} {} ({})", n.0.label(), n.1, id_of(n)));
                Err(NotServed::NotHeld { citation, names: names.collect() })
            }
        })
    }

    /// What is held and what is not, by rank; also by year when one rank is asked for.
    pub fn coverage(&self, filters: &Filters) -> CoverageAnswer {
        let year = |day: Option<Day>| day.map(|d| ymd(d).0);
        let (from, to) = (year(filters.from), year(filters.to));
        let by_year = filters.ranks.len() == 1;
        /// Rank and year, the three counts, first and last year.
        type Group = ((Rank, u16), [u32; 3], (u16, u16));
        let mut groups: Vec<Group> = Vec::new();
        for row in &self.meta.coverage {
            let y = i32::from(row.year);
            let inside = (filters.ranks.is_empty() || filters.ranks.contains(&row.rank))
                && from.is_none_or(|f| y >= f)
                && to.is_none_or(|t| y != 0 && y <= t)
                && filters.jurisdiction.as_deref().is_none_or(|j| j.eq_ignore_ascii_case(&row.jurisdiction));
            if !inside {
                continue;
            }
            let key = (row.rank, if by_year { row.year } else { 0 });
            let at = groups.iter().position(|g| g.0 == key).unwrap_or_else(|| {
                groups.push((key, [0; 3], (u16::MAX, 0)));
                groups.len() - 1
            });
            let (_, counts, years) = &mut groups[at];
            for (total, n) in counts.iter_mut().zip([row.text, row.metadata, row.missing]) {
                *total += n;
            }
            if row.year != 0 {
                *years = (years.0.min(row.year), years.1.max(row.year));
            }
        }
        groups.sort_unstable_by_key(|g| g.0);
        let lines = groups.into_iter().map(|((rank, _), [text, metadata, missing], (first, last))| {
            let all = text + metadata + missing;
            let official = all > 0 && self.meta.official_denominators.iter().any(|r| r == rank.slug());
            CoverageLine {
                rank: rank.slug(),
                label: rank.label(),
                years: match (first, last) {
                    (_, 0) => "sin fecha".into(),
                    (a, b) if a == b => a.to_string(),
                    (a, b) => format!("{a}-{b}"),
                },
                text,
                metadata,
                missing,
                percent: official.then_some(100.0 * text as f32 / all as f32),
            }
        });
        CoverageAnswer {
            lines: lines.collect(),
            norms: self.meta.norms,
            units: self.meta.units,
            corpus: self.meta.corpus.clone(),
            built: self.meta.built.clone(),
            cut: self.meta.cut.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only `cites` is under test, which reads nothing from the data.
    fn read(text: &str) -> Vec<(String, usize)> {
        cites(text).iter().map(|c| (id_of(&c.norms[0]), c.articles.len())).collect()
    }

    #[test]
    fn an_id_takes_the_article_next_to_it_and_nothing_else() {
        let civil = |articles| ("pe:dleg:295".to_string(), articles);
        for text in ["pe:dleg:295 art. 1351", "pe:dleg:295, el artículo 1351", "pe:dleg:295 (art. 1351)",
            "pe:dleg:295; art. 1351", "pe:dleg:295: art. 1351", "pe:dleg:295 - art. 1351", " pe:dleg:295\nart. 1351"]
        {
            assert_eq!(read(text), [civil(1)], "{text}");
        }
        assert_eq!(read("pe:dleg:295 indemnización por daños"), [civil(0)]);
        let other = ("pe:ley:29733".to_string(), 1);
        assert_eq!(read("pe:dleg:295, Ley 29733 art. 14"), [civil(0), other.clone()]);
        assert_eq!(read("pe:dleg:295 art. 5 de la Ley 29733"), [civil(0), other]);
        let words = "pe:dleg:295 indemnización por daños";
        assert_eq!(cites(words)[0].end, 11);
    }

    #[test]
    fn repeated_citations_count_once_and_the_rest_are_announced() {
        let (cites, more) = first_distinct(citation::parse(&"CPC; ".repeat(50)));
        assert!(cites.len() <= 1 && !more);
        let many: String = (1..40).map(|n| format!("art. {n} del Código Civil; ")).collect();
        let (cites, more) = first_distinct(citation::parse(&many));
        assert_eq!((cites.len(), more), (MOST_CITES, true));
    }
}
