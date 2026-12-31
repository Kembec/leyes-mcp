//! Search lists: for each term, the documents that hold it and how much each one weighs.
//!
//! A list is a header (list length, document count, highest impact), a table with one entry per block and the
//! blocks. Full blocks hold 128 documents as bit-packed differences followed by one impact byte per document; the
//! last, shorter block uses varints. The table lets a search skip whole blocks without unpacking them.

use std::ops::Range;

use bitpacking::{BitPacker, BitPacker4x};
use fst::Map;

use crate::container::{DataError, DataFile, Section, SectionBytes};

mod builder;
pub use builder::{PostingsBuilder, PostingsStats};

const BLOCK: usize = BitPacker4x::BLOCK_LEN;
const LIST_HEADER: usize = 9;
const BLOCK_ENTRY: usize = 10;
/// What [`Cursor::doc`] returns once the list is over. No document can have this number.
pub const END: u32 = u32::MAX;

const BAD_LIST: DataError = DataError::Damaged("search list");

/// The terms and lists of an open data file.
#[derive(Clone)]
pub struct Postings {
    terms: Map<SectionBytes>,
    file: DataFile,
}

impl Postings {
    pub fn open(file: &DataFile) -> Result<Self, DataError> {
        let terms = Map::new(file.section(Section::Terms)?);
        let terms = terms.map_err(|_| DataError::Damaged("term dictionary"))?;
        Ok(Postings { terms, file: file.clone() })
    }

    /// Every term, to walk by prefix or by similarity. The values are only meaningful here.
    pub fn terms(&self) -> &Map<SectionBytes> {
        &self.terms
    }

    /// The list of a term, or `None` when no document holds it.
    pub fn cursor(&self, term: &str) -> Result<Option<Cursor<'_>>, DataError> {
        let Some(at) = self.terms.get(term) else { return Ok(None) };
        let header = self.file.bytes(Section::Postings, at, LIST_HEADER)?;
        let len = u32_at(header, 0) as usize;
        Cursor::new(self.file.bytes(Section::Postings, at, len)?).map(Some)
    }
}

/// Little-endian `u32`; zero past the end, which list validation turns into an error.
fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).and_then(|s| s.try_into().ok()).map_or(0, u32::from_le_bytes)
}

#[derive(Clone, Copy)]
struct Block {
    last: u32,
    at: usize,
    bits: u8,
    max: u8,
}

/// Position in the list of one term. Starts at its first document.
#[derive(Clone)]
pub struct Cursor<'a> {
    table: &'a [u8],
    body: &'a [u8],
    count: u32,
    max: u8,
    blocks: usize,
    /// Block whose documents are in `docs`.
    block: usize,
    /// Block chosen by `seek_block`, never before `block`.
    ahead: usize,
    docs: [u32; BLOCK],
    impacts: [u8; BLOCK],
    len: usize,
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(list: &'a [u8]) -> Result<Self, DataError> {
        if list.len() < LIST_HEADER {
            return Err(BAD_LIST);
        }
        let count = u32_at(list, 4);
        let blocks = (count as usize).div_ceil(BLOCK);
        let body_at = LIST_HEADER + blocks * BLOCK_ENTRY;
        let table = list.get(LIST_HEADER..body_at).ok_or(BAD_LIST)?;
        let mut cursor = Cursor {
            table,
            body: &list[body_at..],
            count,
            max: list[8],
            blocks,
            block: 0,
            ahead: 0,
            docs: [END; BLOCK],
            impacts: [0; BLOCK],
            len: 0,
            at: 0,
        };
        cursor.validate()?;
        cursor.load(0);
        Ok(cursor)
    }

    /// Checks everything that `load` relies on, so that moving the cursor cannot fail.
    fn validate(&self) -> Result<(), DataError> {
        let mut previous = None;
        for number in 0..self.blocks {
            let block = self.entry(number);
            let in_order = previous.is_none_or(|last| last < block.last) && block.last != END;
            let fits = if self.block_len(number) == BLOCK {
                block.bits <= 32 && block.at + packed_len(block.bits) + BLOCK <= self.body.len()
            } else {
                block.at <= self.body.len()
            };
            if !in_order || !fits || block.max > self.max {
                return Err(BAD_LIST);
            }
            previous = Some(block.last);
        }
        Ok(())
    }

    fn entry(&self, number: usize) -> Block {
        let raw = &self.table[number * BLOCK_ENTRY..(number + 1) * BLOCK_ENTRY];
        Block { last: u32_at(raw, 0), at: u32_at(raw, 4) as usize, bits: raw[8], max: raw[9] }
    }

    fn block_len(&self, number: usize) -> usize {
        (self.count as usize - number * BLOCK).min(BLOCK)
    }

    fn load(&mut self, number: usize) {
        (self.block, self.ahead, self.at) = (number, number, 0);
        if number >= self.blocks {
            self.len = 0;
            return;
        }
        let block = self.entry(number);
        let base = if number == 0 { 0 } else { self.entry(number - 1).last };
        self.len = self.block_len(number);
        let bytes = &self.body[block.at..];
        if self.len == BLOCK {
            let (packed, impacts) = bytes.split_at(packed_len(block.bits));
            BitPacker4x::new().decompress_sorted(base, packed, &mut self.docs, block.bits);
            self.impacts.copy_from_slice(&impacts[..BLOCK]);
            return;
        }
        let mut bytes = bytes.iter().copied();
        let mut doc = base;
        for i in 0..self.len {
            doc = doc.wrapping_add(read_varint(&mut bytes));
            self.docs[i] = doc;
            self.impacts[i] = bytes.next().unwrap_or(0);
        }
    }

    /// Documents that hold the term.
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Current document, or [`END`].
    pub fn doc(&self) -> u32 {
        if self.at < self.len { self.docs[self.at] } else { END }
    }

    /// Weight of the term in the current document; 0 at the end.
    pub fn impact(&self) -> u8 {
        if self.at < self.len { self.impacts[self.at] } else { 0 }
    }

    /// Moves to the next document and returns it.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u32 {
        self.at += 1;
        if self.at >= self.len && self.block < self.blocks {
            self.load(self.block + 1);
        }
        self.doc()
    }

    /// Moves to the first document at or after `doc`, never backwards, and returns it.
    pub fn seek(&mut self, doc: u32) -> u32 {
        if self.doc() >= doc {
            return self.doc();
        }
        let target = self.find_block(doc);
        if target != self.block {
            self.load(target);
        }
        self.at += self.docs[self.at..self.len].partition_point(|d| *d < doc);
        self.doc()
    }

    /// First block, from the current one on, that can hold `doc`.
    fn find_block(&self, doc: u32) -> usize {
        let (mut low, mut high) = (self.block, self.blocks);
        while low < high {
            let middle = low + (high - low) / 2;
            if self.entry(middle).last < doc { low = middle + 1 } else { high = middle }
        }
        low
    }

    /// Points `block_max` and `block_last` at the block that can hold `doc`, without unpacking it or moving.
    pub fn seek_block(&mut self, doc: u32) {
        self.ahead = self.find_block(doc);
    }

    /// Highest impact in the block chosen by `seek_block`, or in the current one.
    pub fn block_max(&self) -> u8 {
        if self.ahead < self.blocks { self.entry(self.ahead).max } else { 0 }
    }

    /// Last document of that same block, or [`END`] past the last one.
    pub fn block_last(&self) -> u32 {
        if self.ahead < self.blocks { self.entry(self.ahead).last } else { END }
    }

    /// Highest impact in the whole list.
    pub fn term_max(&self) -> u8 {
        self.max
    }
}

fn packed_len(bits: u8) -> usize {
    usize::from(bits) * BLOCK / 8
}

fn read_varint(bytes: &mut impl Iterator<Item = u8>) -> u32 {
    let mut value = 0;
    for shift in (0..35).step_by(7) {
        let byte = bytes.next().unwrap_or(0);
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            break;
        }
    }
    value
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub doc: u32,
    pub score: f64,
}

/// The `k` documents with the highest sum of weight × impact, best first; ties go to the lower document.
///
/// Block-max WAND: skips the stretches whose upper bound cannot enter the result, and returns exactly what scoring
/// every document inside `within` would. Cursors whose weight is not a positive finite number are ignored.
pub fn top_k(
    cursors: Vec<(Cursor<'_>, f32)>,
    k: usize,
    within: Range<u32>,
    mut filter: impl FnMut(u32) -> bool,
) -> Vec<Hit> {
    let mut lists: Vec<(Cursor<'_>, f64)> = cursors
        .into_iter()
        .filter(|(_, weight)| weight.is_finite() && *weight > 0.0)
        .map(|(cursor, weight)| (cursor, f64::from(weight)))
        .collect();
    // Sorted best first. `k` is small, so inserting in place is cheaper than a heap.
    let mut best: Vec<Hit> = Vec::with_capacity(k.min(1024) + 1);
    let mut order: Vec<usize> = (0..lists.len()).collect();
    if k == 0 {
        return best;
    }
    if within.start > 0 {
        lists.iter_mut().for_each(|(cursor, _)| {
            cursor.seek(within.start);
        });
    }
    loop {
        order.sort_unstable_by_key(|i| lists[*i].0.doc());
        let floor = if best.len() == k { best[k - 1].score } else { -1.0 };
        let Some((pivot, last)) = find_pivot(&lists, &order, floor) else { return best };
        if pivot >= within.end {
            return best;
        }
        let (leading, rest) = order.split_at(last + 1);
        let mut bound = 0.0;
        let mut block_end = END;
        for i in leading {
            let (cursor, weight) = &mut lists[*i];
            cursor.seek_block(pivot);
            bound += *weight * f64::from(cursor.block_max());
            block_end = block_end.min(cursor.block_last());
        }
        if !can_enter(bound, floor) {
            let next = rest.first().map_or(END, |i| lists[*i].0.doc());
            let target = next.min(block_end.saturating_add(1));
            leading.iter().for_each(|i| {
                lists[*i].0.seek(target);
            });
            continue;
        }
        leading.iter().for_each(|i| {
            lists[*i].0.seek(pivot);
        });
        if filter(pivot) {
            // Added in the caller's order, so that the sum does not depend on how the lists were visited.
            let holding = lists.iter().filter(|(cursor, _)| cursor.doc() == pivot);
            let score = holding.map(|(cursor, weight)| weight * f64::from(cursor.impact())).sum();
            if score > floor {
                let at = best.partition_point(|hit| hit.score >= score);
                best.insert(at, Hit { doc: pivot, score });
                best.truncate(k);
            }
        }
        for (cursor, _) in lists.iter_mut().filter(|(cursor, _)| cursor.doc() == pivot) {
            cursor.next();
        }
    }
}

/// Bounds are added in another order than scores; the margin covers the difference in rounding.
fn can_enter(bound: f64, floor: f64) -> bool {
    bound * (1.0 + 1e-12) > floor
}

/// First document that could enter, and the position in `order` of the last list standing on or before it.
fn find_pivot(lists: &[(Cursor<'_>, f64)], order: &[usize], floor: f64) -> Option<(u32, usize)> {
    let mut bound = 0.0;
    for (position, i) in order.iter().enumerate() {
        let (cursor, weight) = &lists[*i];
        let doc = cursor.doc();
        if doc == END {
            return None;
        }
        bound += weight * f64::from(cursor.term_max());
        if can_enter(bound, floor) {
            let same = order[position + 1..].iter().take_while(|i| lists[**i].0.doc() == doc).count();
            return Some((doc, position + same));
        }
    }
    None
}

#[cfg(test)]
mod tests;
