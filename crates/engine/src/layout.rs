//! What each section of the data file holds: the only agreement between the builder and the engine.
//!
//! | Section | Content |
//! |---|---|
//! | `Meta` | postcard of [`Meta`] |
//! | `Norms` | count `u32`, then count + 1 rows of 24 B ([`NormRow`]) |
//! | `NormIndex` | `fst::Map` from norm id to norm number |
//! | `Units` | [`Unit`], 32 B each, grouped by norm in norm order, in reading order inside each norm |
//! | `Contexts` | count `u32`, count + 1 offsets `u32`, UTF-8 strings; number 0 is the empty context |
//! | `Citations` | (norm, label, unit), 12 B each, sorted; the first unit of a pair is the preferred one |
//! | `Edges` | norm count `u32`, count + 1 offsets `u32`, [`Edge`] of 28 B sorted by acting norm |
//! | `EdgesByTarget` | norm count `u32`, count + 1 offsets `u32`, edge numbers `u32` sorted by receiving norm |
//! | `Terms`, `Postings` | written by `PostingsBuilder`: document = unit number, impact = [`impact`] |
//! | `TextBlocks`, `TextIndex`, `TextDictionary` | written by `DataWriter`; [`Unit::at`] and the rows of `Norms`, whose records are postcard [`Norm`], address them |
//!
//! Integers are little endian. A norm known only from a catalogue is a [`Norm`] with `have: Missing` and no units.

use fst::{Map, MapBuilder};

use crate::container::{DataError, DataFile, Section, SectionBytes};
use crate::model::{Day, Edge, Have, Label, Meta, Norm, Rank, Status, Unit, EDGE_BYTES, UNIT_BYTES};

const ROW: usize = 24;
const CITATION: usize = 12;

// ---- Impact ----------------------------------------------------------------------------------------------

/// The four fields of a unit, in the order used by [`FieldCounts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Field {
    /// The unit without its heading line.
    Text = 0,
    /// The heading of the article ("Artículo 1351.- Noción de contrato").
    Heading = 1,
    /// Book, title and chapter it belongs to.
    Context = 2,
    /// Title of the norm.
    Title = 3,
}

/// One number per [`Field`]: occurrences of a term, terms in the field, or the average of the latter.
pub type FieldCounts = [f32; 4];

const FIELD_WEIGHT: FieldCounts = [1.0, 3.0, 1.2, 1.5];
/// How much a long field dilutes a term.
const FIELD_B: FieldCounts = [0.6, 0.4, 0.3, 0.3];
const K1: f32 = 1.4;

/// BM25F saturation of a term in a unit, over 255, never 0 when the term occurs.
///
/// Rarity is left out on purpose: the engine multiplies by [`idf`] with the length of the list, so the byte
/// spends all its precision on the unit. `lengths` and `averages` count indexed terms (`text::term`).
pub fn impact(occurrences: &FieldCounts, lengths: &FieldCounts, averages: &FieldCounts) -> u8 {
    let mut weighted = 0.0;
    for i in 0..4 {
        if occurrences[i] > 0.0 {
            let relative = lengths[i] / averages[i].max(1.0);
            weighted += FIELD_WEIGHT[i] * occurrences[i] / (1.0 - FIELD_B[i] + FIELD_B[i] * relative);
        }
    }
    if weighted <= 0.0 {
        return 0;
    }
    (255.0 * weighted / (K1 + weighted)).round().clamp(1.0, 255.0) as u8
}

/// Rarity of a term held by `holding` of `units` units.
pub fn idf(units: u32, holding: u32) -> f32 {
    let (n, df) = (units as f32, holding as f32);
    (1.0 + (n - df + 0.5).max(0.0) / (df + 0.5)).ln()
}

// ---- Encoding --------------------------------------------------------------------------------------------

const TOO_BIG: DataError = DataError::Misuse("a section passes the size its offsets can address");

fn code<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, DataError> {
    postcard::to_allocvec(value).map_err(|_| DataError::Misuse("a record cannot be encoded"))
}

fn count32(n: usize) -> Result<u32, DataError> {
    u32::try_from(n).map_err(|_| TOO_BIG)
}

pub fn encode_meta(meta: &Meta) -> Result<Vec<u8>, DataError> {
    code(meta)
}

/// `pe` is 0; `pe-cus` is the letters after the dash.
pub fn jurisdiction_code(jurisdiction: &str) -> u32 {
    let region = jurisdiction.split_once('-').map_or("", |(_, r)| r);
    region.bytes().take(4).fold(0, |code, b| code << 8 | u32::from(b.to_ascii_lowercase()))
}

/// Record of a norm, for the text space: hundreds of thousands of them share most of their words.
pub fn encode_norm(norm: &Norm) -> Result<Vec<u8>, DataError> {
    code(norm)
}

/// `units` must already be grouped by norm, in norm order. `places` says where each record starts in the text
/// space, one after another, and where the last one ends.
pub fn encode_norms(norms: &[Norm], units: &[Unit], places: &[u64]) -> Result<Vec<u8>, DataError> {
    let Some((&end, starts)) = places.split_last().filter(|(_, starts)| starts.len() == norms.len()) else {
        return Err(DataError::Misuse("each norm needs the place of its record"));
    };
    let stray = units.last().is_some_and(|u| u.norm as usize >= norms.len());
    if stray || units.windows(2).any(|w| w[0].norm > w[1].norm) {
        return Err(DataError::Misuse("units are not grouped by norm"));
    }
    let mut rows = Vec::with_capacity(4 + (norms.len() + 1) * ROW);
    rows.extend_from_slice(&count32(norms.len())?.to_le_bytes());
    let mut first = 0usize;
    for (number, (norm, start)) in norms.iter().zip(starts).enumerate() {
        first += units[first..].iter().take_while(|u| (u.norm as usize) < number).count();
        rows.extend_from_slice(&start.to_le_bytes());
        rows.extend_from_slice(&count32(first)?.to_le_bytes());
        rows.extend_from_slice(&norm.published.to_le_bytes());
        rows.extend_from_slice(&jurisdiction_code(&norm.jurisdiction).to_le_bytes());
        let consolidated = match norm.sources.first().and_then(|s| s.consolidated) {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        rows.extend_from_slice(&[norm.rank as u8, norm.status as u8, norm.have as u8, consolidated]);
    }
    rows.extend_from_slice(&end.to_le_bytes());
    rows.extend_from_slice(&count32(units.len())?.to_le_bytes());
    rows.extend_from_slice(&[0; ROW - 12]);
    Ok(rows)
}

/// Ids must be unique.
pub fn encode_norm_index(norms: &[Norm]) -> Result<Vec<u8>, DataError> {
    const REPEATED: DataError = DataError::Misuse("two norms share an id");
    let mut ids: Vec<(&str, u64)> = norms.iter().zip(0..).map(|(n, i)| (n.id.as_str(), i)).collect();
    ids.sort_unstable();
    let mut map = MapBuilder::memory();
    for (id, number) in ids {
        map.insert(id, number).map_err(|_| REPEATED)?;
    }
    map.into_inner().map_err(|_| REPEATED)
}

pub fn encode_units(units: &[Unit]) -> Vec<u8> {
    units.iter().flat_map(|u| u.to_bytes()).collect()
}

/// The first string must be empty: it is the context of a unit that has none.
pub fn encode_contexts<S: AsRef<str>>(contexts: &[S]) -> Result<Vec<u8>, DataError> {
    if contexts.first().is_none_or(|c| !c.as_ref().is_empty()) {
        return Err(DataError::Misuse("context 0 must be empty"));
    }
    let mut out = count32(contexts.len())?.to_le_bytes().to_vec();
    let mut end = 0usize;
    out.extend_from_slice(&0u32.to_le_bytes());
    for context in contexts {
        end += context.as_ref().len();
        out.extend_from_slice(&count32(end)?.to_le_bytes());
    }
    for context in contexts {
        out.extend_from_slice(context.as_ref().as_bytes());
    }
    Ok(out)
}

/// Units without a label are left out. When a norm holds the same label twice, the preferred source goes first,
/// then an article of the norm itself before one of the decree that approves it, then reading order.
pub fn encode_citations(units: &[Unit]) -> Result<Vec<u8>, DataError> {
    count32(units.len())?;
    let mut rows: Vec<(u32, u32, u8, u8, u32)> = units
        .iter()
        .zip(0u32..)
        .filter(|(u, _)| u.label != Label::NONE)
        .map(|(u, i)| (u.norm, u.label.0, u.source, u.kind as u8, i))
        .collect();
    rows.sort_unstable();
    let mut out = Vec::with_capacity(rows.len() * CITATION);
    for (norm, label, _, _, unit) in rows {
        for number in [norm, label, unit] {
            out.extend_from_slice(&number.to_le_bytes());
        }
    }
    Ok(out)
}

fn offsets(norms: u32, owners: impl Iterator<Item = u32>) -> Result<Vec<u8>, DataError> {
    const STRAY: DataError = DataError::Misuse("an edge names a norm that is not there");
    let mut counts = vec![0u32; norms as usize + 1];
    for owner in owners {
        *counts.get_mut(owner as usize + 1).ok_or(STRAY)? += 1;
    }
    let mut out = norms.to_le_bytes().to_vec();
    let mut total = 0u32;
    for count in counts {
        total = total.checked_add(count).ok_or(TOO_BIG)?;
        out.extend_from_slice(&total.to_le_bytes());
    }
    Ok(out)
}

/// The `Edges` and `EdgesByTarget` sections. Sorts `edges`.
pub fn encode_edges(norms: u32, edges: &mut [Edge]) -> Result<(Vec<u8>, Vec<u8>), DataError> {
    let count = count32(edges.len())?;
    edges.sort_unstable_by_key(|e| (e.from, e.relation, e.to, e.to_label, e.unit, e.evidence_at));
    let mut out = offsets(norms, edges.iter().map(|e| e.from))?;
    out.extend(edges.iter().flat_map(|e| e.to_bytes()));
    let mut order: Vec<u32> = (0..count).collect();
    order.sort_by_key(|&i| {
        let e = &edges[i as usize];
        (e.to, e.relation, e.to_label, e.from)
    });
    let mut back = offsets(norms, edges.iter().map(|e| e.to))?;
    back.extend(order.into_iter().flat_map(u32::to_le_bytes));
    Ok((out, back))
}

// ---- Decoding --------------------------------------------------------------------------------------------

const BAD: DataError = DataError::Damaged("tables");

fn u32_at(b: &[u8], at: usize) -> Result<u32, DataError> {
    Ok(u32::from_le_bytes(b.get(at..at + 4).ok_or(BAD)?.try_into().map_err(|_| BAD)?))
}

fn u64_at(b: &[u8], at: usize) -> Result<u64, DataError> {
    Ok(u64::from(u32_at(b, at)?) | u64::from(u32_at(b, at + 4)?) << 32)
}

/// What the engine asks of a norm for every candidate, without decoding the whole record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NormRow {
    body: u64,
    pub first_unit: u32,
    pub published: Day,
    pub jurisdiction: u32,
    pub rank: Rank,
    pub status: Status,
    pub have: Have,
    pub consolidated: Option<bool>,
}

/// Typed access to the tables of an open data file. Reads only the pages it needs.
#[derive(Clone)]
pub struct Tables {
    file: DataFile,
    ids: Map<SectionBytes>,
    norms: u32,
    units: u32,
    citations: u32,
}

impl Tables {
    pub fn open(file: &DataFile) -> Result<Self, DataError> {
        let ids = Map::new(file.section(Section::NormIndex)?).map_err(|_| DataError::Damaged("norm index"))?;
        let norms = u32_at(file.bytes(Section::Norms, 0, 4)?, 0)?;
        let rows = |section, size: usize| -> Result<u32, DataError> {
            u32::try_from(file.section_len(section)? / size as u64).map_err(|_| BAD)
        };
        let (units, citations) = (rows(Section::Units, UNIT_BYTES)?, rows(Section::Citations, CITATION)?);
        Ok(Tables { file: file.clone(), ids, norms, units, citations })
    }

    pub fn meta(&self) -> Result<Meta, DataError> {
        postcard::from_bytes(self.file.section(Section::Meta)?.as_ref()).map_err(|_| BAD)
    }

    pub fn norm_count(&self) -> u32 {
        self.norms
    }

    pub fn unit_count(&self) -> u32 {
        self.units
    }

    pub fn norm_number(&self, id: &str) -> Option<u32> {
        self.ids.get(id).and_then(|n| u32::try_from(n).ok())
    }

    /// Every id, to walk by prefix.
    pub fn ids(&self) -> &Map<SectionBytes> {
        &self.ids
    }

    pub fn row(&self, norm: u32) -> Result<NormRow, DataError> {
        if norm >= self.norms {
            return Err(DataError::OutOfRange);
        }
        let b = self.file.bytes(Section::Norms, 4 + u64::from(norm) * ROW as u64, ROW)?;
        Ok(NormRow {
            body: u64_at(b, 0)?,
            first_unit: u32_at(b, 8)?,
            published: u32_at(b, 12)? as Day,
            jurisdiction: u32_at(b, 16)?,
            rank: Rank::from_code(b[20]).ok_or(BAD)?,
            status: Status::from_code(b[21]).ok_or(BAD)?,
            have: Have::from_code(b[22]).ok_or(BAD)?,
            consolidated: [None, Some(false), Some(true)].get(usize::from(b[23])).copied().ok_or(BAD)?,
        })
    }

    /// Place of the record and first unit of the row after `norm`: where `norm` ends.
    fn end(&self, norm: u32) -> Result<(u64, u32), DataError> {
        let b = self.file.bytes(Section::Norms, 4 + (u64::from(norm) + 1) * ROW as u64, 12)?;
        Ok((u64_at(b, 0)?, u32_at(b, 8)?))
    }

    pub fn norm(&self, norm: u32) -> Result<Norm, DataError> {
        let (from, (to, _)) = (self.row(norm)?.body, self.end(norm)?);
        let len = to.checked_sub(from).and_then(|n| u32::try_from(n).ok()).ok_or(BAD)?;
        postcard::from_bytes(&self.file.packed(from, len)?).map_err(|_| BAD)
    }

    /// Units of a norm, in reading order.
    pub fn units_of(&self, norm: u32) -> Result<std::ops::Range<u32>, DataError> {
        Ok(self.row(norm)?.first_unit..self.end(norm)?.1)
    }

    pub fn unit(&self, unit: u32) -> Result<Unit, DataError> {
        let bytes = self.file.bytes(Section::Units, u64::from(unit) * UNIT_BYTES as u64, UNIT_BYTES)?;
        Unit::from_bytes(bytes).ok_or(BAD)
    }

    pub fn text(&self, at: u64, len: u32) -> Result<String, DataError> {
        self.file.text(at, len)
    }

    pub fn context(&self, context: u32) -> Result<String, DataError> {
        let count = u32_at(self.file.bytes(Section::Contexts, 0, 4)?, 0)?;
        if context >= count {
            return Err(BAD);
        }
        let ends = self.file.bytes(Section::Contexts, 4 + u64::from(context) * 4, 8)?;
        let (from, to) = (u32_at(ends, 0)?, u32_at(ends, 4)?);
        let strings = 4 + (u64::from(count) + 1) * 4;
        let len = to.checked_sub(from).ok_or(BAD)? as usize;
        let bytes = self.file.bytes(Section::Contexts, strings + u64::from(from), len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| BAD)
    }

    fn citation(&self, at: u32) -> Result<(u32, u32, u32), DataError> {
        let b = self.file.bytes(Section::Citations, u64::from(at) * CITATION as u64, CITATION)?;
        Ok((u32_at(b, 0)?, u32_at(b, 4)?, u32_at(b, 8)?))
    }

    /// Units with that exact label in that norm, the preferred one first.
    pub fn units_cited(&self, norm: u32, label: Label) -> Result<Vec<u32>, DataError> {
        let (mut low, mut high) = (0, self.citations);
        while low < high {
            let middle = low + (high - low) / 2;
            let (n, l, _) = self.citation(middle)?;
            if (n, l) < (norm, label.0) {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let mut out = Vec::new();
        while low < self.citations {
            let (n, l, unit) = self.citation(low)?;
            if (n, l) != (norm, label.0) {
                break;
            }
            out.push(unit);
            low += 1;
        }
        Ok(out)
    }

    fn span(&self, section: Section, norm: u32) -> Result<(u64, std::ops::Range<u32>), DataError> {
        let count = u32_at(self.file.bytes(section, 0, 4)?, 0)?;
        if norm >= count {
            return Err(DataError::OutOfRange);
        }
        let ends = self.file.bytes(section, 4 + u64::from(norm) * 4, 8)?;
        Ok((4 + (u64::from(count) + 1) * 4, u32_at(ends, 0)?..u32_at(ends, 4)?))
    }

    fn edge(&self, base: u64, number: u32) -> Result<Edge, DataError> {
        let at = base + u64::from(number) * EDGE_BYTES as u64;
        Edge::from_bytes(self.file.bytes(Section::Edges, at, EDGE_BYTES)?).ok_or(BAD)
    }

    /// How many times other norms name `norm`.
    pub fn times_named(&self, norm: u32) -> Result<u32, DataError> {
        let (_, places) = self.span(Section::EdgesByTarget, norm)?;
        Ok(places.end.saturating_sub(places.start))
    }

    /// What `norm` does to others.
    pub fn edges_from(&self, norm: u32) -> Result<Vec<Edge>, DataError> {
        let (base, numbers) = self.span(Section::Edges, norm)?;
        numbers.map(|n| self.edge(base, n)).collect()
    }

    /// What others do to `norm`.
    pub fn edges_to(&self, norm: u32) -> Result<Vec<Edge>, DataError> {
        let (base, _) = self.span(Section::Edges, norm)?;
        let (order, places) = self.span(Section::EdgesByTarget, norm)?;
        let number = |p: u32| -> Result<u32, DataError> {
            u32_at(self.file.bytes(Section::EdgesByTarget, order + u64::from(p) * 4, 4)?, 0)
        };
        places.map(|p| self.edge(base, number(p)?)).collect()
    }
}
