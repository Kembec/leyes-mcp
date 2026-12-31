//! What the data file holds: norms, their citable units, and how they relate.

use serde::{Deserialize, Serialize};

pub use crate::label::{parse_roman, roman, Label, LabelKind, PROVISION_GROUPS};

macro_rules! coded_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$note:meta])* $variant:ident = $slug:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[repr(u8)]
        pub enum $name { $($(#[$note])* $variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn slug(self) -> &'static str {
                match self { $($name::$variant => $slug),+ }
            }

            pub fn from_slug(slug: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.slug() == slug)
            }

            pub fn from_code(code: u8) -> Option<Self> {
                Self::ALL.get(code as usize).copied()
            }
        }
    };
}

coded_enum! {
    /// The rank of a norm, as the contract names it.
    Rank {
        Const = "const", Ley = "ley", LeyOrg = "ley_org", Rl = "rl", Dleg = "dleg", Dley = "dley",
        Du = "du", Ds = "ds", Dsext = "dsext", Rs = "rs", Rm = "rm", Rvm = "rvm", Rd = "rd",
        Res = "res", OrdReg = "ord_reg", OrdMun = "ord_mun", Acuerdo = "acuerdo", Tc = "tc",
        Other = "other",
    }
}

impl Rank {
    /// Name used in citations.
    pub fn label(self) -> &'static str {
        match self {
            Rank::Const => "Constitución",
            Rank::Ley => "Ley",
            Rank::LeyOrg => "Ley Orgánica",
            Rank::Rl => "Resolución Legislativa",
            Rank::Dleg => "Decreto Legislativo",
            Rank::Dley => "Decreto Ley",
            Rank::Du => "Decreto de Urgencia",
            Rank::Ds => "Decreto Supremo",
            Rank::Dsext => "Decreto Supremo Extraordinario",
            Rank::Rs => "Resolución Suprema",
            Rank::Rm => "Resolución Ministerial",
            Rank::Rvm => "Resolución Viceministerial",
            Rank::Rd => "Resolución Directoral",
            Rank::Res => "Resolución",
            Rank::OrdReg => "Ordenanza Regional",
            Rank::OrdMun => "Ordenanza Municipal",
            Rank::Acuerdo => "Acuerdo",
            Rank::Tc => "Sentencia del Tribunal Constitucional",
            Rank::Other => "Norma",
        }
    }

    /// Level in the hierarchy of norms (Constitution, arts. 51 and 200): lower prevails.
    pub fn level(self) -> u8 {
        match self {
            Rank::Const => 1,
            Rank::Ley | Rank::LeyOrg | Rank::Rl | Rank::Dleg | Rank::Dley | Rank::Du => 2,
            Rank::OrdReg | Rank::OrdMun => 2,
            Rank::Ds | Rank::Dsext => 3,
            Rank::Rs => 4,
            Rank::Rm => 5,
            Rank::Rvm | Rank::Rd | Rank::Res => 6,
            Rank::Acuerdo | Rank::Tc | Rank::Other => 7,
        }
    }
}

coded_enum! {
    /// Whether a norm is in force. `Unknown` is the honest default.
    Status { InForce = "in_force", Repealed = "repealed", Unknown = "unknown" }
}

coded_enum! {
    TextQuality { Native = "native", Ocr = "ocr", None = "none" }
}

coded_enum! {
    /// What the holder has of a norm.
    Have { Text = "text", Metadata = "metadata", Missing = "missing" }
}

coded_enum! {
    Relation {
        Modifies = "modifies", Repeals = "repeals", Incorporates = "incorporates",
        Regulates = "regulates", Cites = "cites",
    }
}

coded_enum! {
    UnitKind {
        /// An article of the norm itself.
        Article = "article",
        /// An article of the decree that only approves the norm people mean when they cite it.
        ApprovingArticle = "approving_article",
        /// A numbered complementary, transitory, final or repealing provision.
        Provision = "provision",
        /// Title, recitals and everything before the first article.
        Preamble = "preamble",
        /// Text without article structure: annexes and unstructured resolutions.
        Annex = "annex",
    }
}

/// Days since 1970-01-01, or [`NO_DATE`].
pub type Day = i32;
pub const NO_DATE: Day = i32::MIN;

/// Civil date to days, after Howard Hinnant's `days_from_civil`.
pub fn day_from_ymd(y: i32, m: u32, d: u32) -> Day {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (m as i32 + if m > 2 { -3 } else { 9 }) + 2) / 5 + d as i32 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn ymd(day: Day) -> (i32, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i32::from(m <= 2), m, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

pub fn parse_day(text: &str) -> Option<Day> {
    let mut parts = text.trim().get(..10)?.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d) && y > 1500).then(|| day_from_ymd(y, m, d))
}

pub fn format_day(day: Day) -> String {
    if day == NO_DATE {
        return "fecha desconocida".into();
    }
    let (y, m, d) = ymd(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Where a text came from.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub name: String,
    pub url: String,
    pub retrieved: Day,
    pub sha256: String,
    /// `Some(true)`: the text already includes later amendments.
    pub consolidated: Option<bool>,
    /// Date up to which the source itself says the text is current.
    pub updated: Day,
    pub quality: TextQuality,
}

/// Everything about a norm except its text.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Norm {
    pub id: String,
    pub rank: Rank,
    pub number: String,
    pub title: String,
    pub issuer: String,
    pub jurisdiction: String,
    pub published: Day,
    pub status: Status,
    pub status_basis: String,
    pub have: Have,
    /// The first source is the preferred one; the others are alternates.
    pub sources: Vec<Source>,
    /// Facts the reader has to know before relying on the text.
    pub notes: Vec<String>,
}

/// A citable piece of text. `at` and `len` address the global text space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unit {
    pub at: u64,
    pub len: u32,
    pub norm: u32,
    pub label: Label,
    pub context: u32,
    pub kind: UnitKind,
    pub status: Status,
    pub source: u8,
    /// [`Unit::AMENDS`] and [`Unit::YEARLY`].
    pub flags: u8,
}

pub const UNIT_BYTES: usize = 32;

impl Unit {
    /// The unit reproduces text that amends another norm.
    pub const AMENDS: u8 = 1;
    /// The norm rules for one fiscal year, such as a budget law.
    pub const YEARLY: u8 = 2;

    pub fn to_bytes(self) -> [u8; UNIT_BYTES] {
        let mut out = [0u8; UNIT_BYTES];
        out[0..8].copy_from_slice(&self.at.to_le_bytes());
        out[8..12].copy_from_slice(&self.len.to_le_bytes());
        out[12..16].copy_from_slice(&self.norm.to_le_bytes());
        out[16..20].copy_from_slice(&self.label.0.to_le_bytes());
        out[20..24].copy_from_slice(&self.context.to_le_bytes());
        out[24] = self.kind as u8;
        out[25] = self.status as u8;
        out[26] = self.source;
        out[27] = self.flags;
        out
    }

    pub fn from_bytes(b: &[u8]) -> Option<Unit> {
        let u32_at = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
        Some(Unit {
            at: u64::from_le_bytes(b.get(0..8)?.try_into().ok()?),
            len: u32_at(8)?,
            norm: u32_at(12)?,
            label: Label(u32_at(16)?),
            context: u32_at(20)?,
            kind: UnitKind::from_code(*b.get(24)?)?,
            status: Status::from_code(*b.get(25)?)?,
            source: *b.get(26)?,
            flags: *b.get(27)?,
        })
    }
}

/// A relation between two norms, with the literal text that states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Edge {
    /// Norm that acts: the one that modifies, repeals, regulates or cites.
    pub from: u32,
    /// Norm that receives the action.
    pub to: u32,
    /// Article acted upon, or [`Label::NONE`] for the whole norm.
    pub to_label: Label,
    /// Unit whose text states the relation.
    pub unit: u32,
    pub evidence_at: u64,
    pub evidence_len: u16,
    pub relation: Relation,
}

pub const EDGE_BYTES: usize = 28;

impl Edge {
    pub fn to_bytes(self) -> [u8; EDGE_BYTES] {
        let mut out = [0u8; EDGE_BYTES];
        out[0..4].copy_from_slice(&self.from.to_le_bytes());
        out[4..8].copy_from_slice(&self.to.to_le_bytes());
        out[8..12].copy_from_slice(&self.to_label.0.to_le_bytes());
        out[12..16].copy_from_slice(&self.unit.to_le_bytes());
        out[16..24].copy_from_slice(&self.evidence_at.to_le_bytes());
        out[24..26].copy_from_slice(&self.evidence_len.to_le_bytes());
        out[26] = self.relation as u8;
        out
    }

    pub fn from_bytes(b: &[u8]) -> Option<Edge> {
        let u32_at = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
        Some(Edge {
            from: u32_at(0)?,
            to: u32_at(4)?,
            to_label: Label(u32_at(8)?),
            unit: u32_at(12)?,
            evidence_at: u64::from_le_bytes(b.get(16..24)?.try_into().ok()?),
            evidence_len: u16::from_le_bytes(b.get(24..26)?.try_into().ok()?),
            relation: Relation::from_code(*b.get(26)?)?,
        })
    }
}

/// Coverage of one rank in one year.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CoverageRow {
    pub rank: Rank,
    pub jurisdiction: String,
    /// 0 when the date is unknown.
    pub year: u16,
    pub text: u32,
    pub metadata: u32,
    pub missing: u32,
}

/// Facts about the whole corpus.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Meta {
    pub corpus: Vec<String>,
    /// Latest date up to which the corpus was collected.
    pub cut: String,
    pub built: String,
    pub norms: u32,
    pub units: u32,
    pub edges: u32,
    pub terms: u32,
    /// Ranks whose denominator comes from an official catalogue.
    pub official_denominators: Vec<String>,
    pub coverage: Vec<CoverageRow>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_keep_number_suffix_and_kind() {
        let label = Label::arabic(108, Some('b'));
        assert_eq!((label.number(), label.suffix()), (108, Some('B')));
        assert_eq!(label.cite(), "art. 108-B");
        assert_eq!(Label::roman(4).cite(), "art. IV del Título Preliminar");
        assert_eq!(Label::provision(2, 1).cite(), "Primera Disposición Complementaria Final");
        assert!(Label::arabic(108, None) < label);
    }

    #[test]
    fn roman_numerals_round_trip_and_reject_noise() {
        for n in 1..60 {
            assert_eq!(parse_roman(&roman(n)), Some(n));
        }
        assert_eq!(parse_roman("IIX"), None);
        assert_eq!(parse_roman("CIVIL"), None);
    }

    #[test]
    fn dates_round_trip() {
        for text in ["1993-12-30", "1904-02-29", "2026-12-31", "1969-12-31"] {
            assert_eq!(format_day(parse_day(text).unwrap()), text);
        }
        assert_eq!(parse_day("2020-13-01"), None);
    }

    #[test]
    fn unit_and_edge_bytes_round_trip() {
        let unit = Unit {
            at: 1 << 40,
            len: 77,
            norm: 3,
            label: Label::arabic(5, None),
            context: 9,
            kind: UnitKind::Provision,
            status: Status::Repealed,
            source: 1,
            flags: Unit::AMENDS,
        };
        assert_eq!(Unit::from_bytes(&unit.to_bytes()), Some(unit));
        let edge = Edge {
            from: 1,
            to: 2,
            to_label: Label::roman(2),
            unit: 5,
            evidence_at: 99,
            evidence_len: 12,
            relation: Relation::Regulates,
        };
        assert_eq!(Edge::from_bytes(&edge.to_bytes()), Some(edge));
        assert_eq!(Unit::from_bytes(&[0; 10]), None);
    }
}
