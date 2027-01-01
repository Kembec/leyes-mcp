//! What the engine answers. Every piece of law in here is a literal copy of the data; the rest are facts about it.

use serde::Serialize;

/// Identity, standing and origin of a norm: goes with every answer that quotes it.
#[derive(Debug, Clone, Serialize)]
pub struct NormInfo {
    pub id: String,
    /// "Ley 29733".
    pub name: String,
    pub title: String,
    pub issuer: String,
    pub rank: &'static str,
    pub jurisdiction: String,
    pub published: Option<String>,
    pub status: &'static str,
    /// What supports `status`; absent when it is `unknown`.
    pub status_basis: Option<String>,
    pub consolidated: Option<bool>,
    pub source: String,
    pub source_url: String,
    /// Date up to which the source says its text is current.
    pub source_updated: Option<String>,
    pub text_quality: &'static str,
    /// What to know before relying on the text.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NormBrief {
    pub id: String,
    pub name: String,
    pub title: String,
    pub published: Option<String>,
    pub status: &'static str,
    pub source_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Found {
    /// "Ley 29733, art. 14".
    pub citation: String,
    pub context: String,
    /// Literal part of the text, `offset` bytes from its start.
    pub snippet: String,
    pub offset: usize,
    pub length: usize,
    /// The question cited exactly this.
    pub cited: bool,
    pub score: f32,
    pub norm: NormInfo,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchAnswer {
    pub results: Vec<Found>,
    /// Citations in the question that could not be served, and why.
    pub unserved: Vec<NotServed>,
    pub cut: String,
}

/// Why a citation has no text to give back.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum NotServed {
    /// More was cited than one answer holds: it has the first `read`, and the rest has to be asked for apart.
    TooMany { read: usize },
    /// The words name no norm.
    NotUnderstood { citation: String },
    /// An article without its norm.
    NormNotNamed { citation: String },
    /// Several norms fit.
    Ambiguous { citation: String, candidates: Vec<NormBrief> },
    /// It exists according to a catalogue; its text is not held. The notes may say which document gathers it.
    TextNotHeld { citation: String, norm: NormBrief, notes: Vec<String> },
    /// Neither the text nor a catalogue entry. It says nothing about whether the norm exists.
    NotHeld { citation: String, names: Vec<String> },
    /// The norm is held and has no article with that number.
    NoSuchArticle {
        citation: String,
        article: String,
        norm: Box<NormInfo>,
        articles: Vec<String>,
        also_in: Vec<NormBrief>,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct Passage {
    pub citation: String,
    pub context: String,
    pub status: &'static str,
    /// Literal text from `offset` to `offset + text.len()`, out of `length` bytes.
    pub text: String,
    pub offset: usize,
    pub length: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Reading {
    pub norm: NormInfo,
    pub passages: Vec<Passage>,
    /// Where to go on reading, when the text did not fit.
    pub next_offset: Option<usize>,
    pub length: usize,
    /// Part of the article the citation names; the article is given whole.
    pub part: Option<String>,
    /// Norms known to modify or repeal what was read.
    pub changed_by: Vec<NormBrief>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReadAnswer {
    pub readings: Vec<Reading>,
    pub unserved: Vec<NotServed>,
    pub cut: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Link {
    pub relation: &'static str,
    /// `received`: `other` acts on the norm asked about. `made`: the other way round.
    pub direction: &'static str,
    pub other: NormBrief,
    /// Article acted upon, when the text names one.
    pub article: Option<String>,
    pub stated_in: String,
    pub evidence: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Trace {
    pub norm: NormInfo,
    pub article: Option<String>,
    pub links: Vec<Link>,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct TraceAnswer {
    pub trace: Option<Trace>,
    pub unserved: Vec<NotServed>,
    pub cut: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CoverageLine {
    pub rank: &'static str,
    pub label: &'static str,
    pub years: String,
    pub text: u32,
    pub metadata: u32,
    pub missing: u32,
    /// Share of the official catalogue whose text is held; absent when no official catalogue was counted.
    pub percent: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CoverageAnswer {
    pub lines: Vec<CoverageLine>,
    pub norms: u32,
    pub units: u32,
    pub corpus: Vec<String>,
    pub built: String,
    pub cut: String,
}
