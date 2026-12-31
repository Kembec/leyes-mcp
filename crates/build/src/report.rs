//! What went into the data file, counted while it is written.

use leyes_engine::model::{ymd, CoverageRow, Have, LabelKind, Norm, Rank, Relation, Status, Unit, UnitKind, NO_DATE};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Default)]
pub struct Report {
    by_rank: BTreeMap<Rank, [u32; 3]>,
    by_source: BTreeMap<String, u32>,
    by_status: BTreeMap<Status, u32>,
    /// Rank, jurisdiction and year to norms with text, with metadata only, and missing.
    rows: BTreeMap<(Rank, String, u16), [u32; 3]>,
    units: u32,
    articles: u32,
    articles_by_status: BTreeMap<Status, u32>,
    without_articles: u32,
    edges: BTreeMap<Relation, u32>,
    pub terms: u64,
    pub postings: u64,
    pub excluded: BTreeMap<String, u32>,
    pub bytes: u64,
}

impl Report {
    pub fn norm(&mut self, norm: &Norm, units: &[Unit]) {
        let year = if norm.published == NO_DATE { 0 } else { u16::try_from(ymd(norm.published).0).unwrap_or(0) };
        let row = (norm.rank, norm.jurisdiction.clone(), year);
        self.rows.entry(row).or_default()[norm.have as usize] += 1;
        self.by_rank.entry(norm.rank).or_default()[norm.have as usize] += 1;
        *self.by_status.entry(norm.status).or_default() += 1;
        if let Some(source) = norm.sources.first().filter(|_| norm.have == Have::Text) {
            *self.by_source.entry(source.name.clone()).or_default() += 1;
        }
        self.units += units.len() as u32;
        let mut articles = 0;
        for unit in units {
            if unit.kind == UnitKind::Article && unit.label.kind() != LabelKind::None {
                articles += 1;
                *self.articles_by_status.entry(unit.status).or_default() += 1;
            }
        }
        self.articles += articles;
        self.without_articles += u32::from(norm.have == Have::Text && articles == 0);
    }

    pub fn edge(&mut self, relation: Relation) {
        *self.edges.entry(relation).or_default() += 1;
    }

    pub fn coverage(&self) -> Vec<CoverageRow> {
        let row = |((rank, jurisdiction, year), have): (&(Rank, String, u16), &[u32; 3])| CoverageRow {
            rank: *rank,
            jurisdiction: jurisdiction.clone(),
            year: *year,
            text: have[Have::Text as usize],
            metadata: have[Have::Metadata as usize],
            missing: have[Have::Missing as usize],
        };
        self.rows.iter().map(row).collect()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "rank\ttext\tmetadata\tmissing")?;
        for (rank, [text, metadata, missing]) in &self.by_rank {
            writeln!(f, "{}\t{text}\t{metadata}\t{missing}", rank.slug())?;
        }
        for (source, norms) in &self.by_source {
            writeln!(f, "source {source}: {norms} norms with text")?;
        }
        for (status, norms) in &self.by_status {
            writeln!(f, "norms {}: {norms}", status.slug())?;
        }
        writeln!(f, "units: {}\narticles: {}", self.units, self.articles)?;
        for (status, articles) in &self.articles_by_status {
            writeln!(f, "articles {}: {articles}", status.slug())?;
        }
        writeln!(f, "norms with text and no article: {}", self.without_articles)?;
        for (relation, edges) in &self.edges {
            writeln!(f, "relations {}: {edges}", relation.slug())?;
        }
        writeln!(f, "terms: {}\npostings: {}", self.terms, self.postings)?;
        for (reason, documents) in &self.excluded {
            writeln!(f, "excluded, {reason}: {documents}")?;
        }
        write!(f, "file: {} bytes", self.bytes)
    }
}
