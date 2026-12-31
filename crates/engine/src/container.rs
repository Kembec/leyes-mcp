//! The data file: named sections behind one mapping, checked page by page the first time each page is read.
//!
//! Layout: header (64 B), section bytes, table (section entries, then one xxh3 per 64 KB page of section bytes).
//! A file that was cut fails to open; a file that was altered fails when the altered page is read.

use std::collections::VecDeque;
use std::fmt;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use memmap2::Mmap;
use xxhash_rust::xxh3::xxh3_64;

mod writer;
pub use writer::{train_dictionary, DataWriter};

const MAGIC: [u8; 8] = *b"LEYESPE\0";
pub const FORMAT_VERSION: u32 = 2;
const HEADER: usize = 64;
const PAGE: usize = 64 * 1024;
const ENTRY: usize = 24;
/// Uncompressed size of every text block but the last.
const TEXT_BLOCK: usize = 32 * 1024;
const CACHED_BLOCKS: usize = 16;

#[derive(Debug)]
pub enum DataError {
    Io(io::Error),
    /// The file does not start as a data file does.
    NotADataFile,
    Version { found: u32 },
    /// The file is shorter than it says, or than any data file.
    Truncated { expected: u64, found: u64 },
    /// The bytes are not the ones that were written.
    Damaged(&'static str),
    MissingSection(Section),
    /// The address is outside the data, or splits a character.
    OutOfRange,
    /// The writer was called in an order that would produce a wrong file.
    Misuse(&'static str),
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataError::Io(e) => write!(f, "data file: {e}"),
            DataError::NotADataFile => write!(f, "this is not a data file"),
            DataError::Version { found } => {
                write!(f, "data file version {found}; this program reads version {FORMAT_VERSION}")
            }
            DataError::Truncated { expected, found } => {
                write!(f, "data file is incomplete: {found} of {expected} bytes")
            }
            DataError::Damaged(what) => write!(f, "data file is damaged: {what}"),
            DataError::MissingSection(section) => write!(f, "data file has no {section:?} section"),
            DataError::OutOfRange => write!(f, "address outside the data file"),
            DataError::Misuse(what) => write!(f, "data writer: {what}"),
        }
    }
}

impl std::error::Error for DataError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DataError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for DataError {
    fn from(e: io::Error) -> Self {
        DataError::Io(e)
    }
}

/// The codes are part of the file format: add new ones, never renumber.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Section {
    Meta = 1,
    Norms = 2,
    NormIndex = 3,
    Units = 4,
    Contexts = 5,
    Edges = 6,
    EdgesByTarget = 7,
    Citations = 8,
    TextBlocks = 9,
    TextIndex = 10,
    TextDictionary = 11,
    Terms = 12,
    Postings = 13,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

struct Entry {
    section: u32,
    at: usize,
    len: usize,
}

struct Inner {
    map: Mmap,
    entries: Vec<Entry>,
    /// End of the section bytes and start of the table.
    table_at: usize,
    sums_at: usize,
    checked: Vec<AtomicU64>,
    text: Mutex<TextCache>,
}

#[derive(Default)]
struct TextCache {
    decompressor: Option<zstd::bulk::Decompressor<'static>>,
    /// Most recently used last.
    blocks: VecDeque<(u64, Arc<Vec<u8>>)>,
}

/// An open data file. Clones share the mapping.
#[derive(Clone)]
pub struct DataFile {
    inner: Arc<Inner>,
}

/// A whole section, already checked, that keeps the file open.
#[derive(Clone)]
pub struct SectionBytes {
    file: DataFile,
    at: usize,
    len: usize,
}

impl AsRef<[u8]> for SectionBytes {
    fn as_ref(&self) -> &[u8] {
        self.file.inner.map.get(self.at..self.at + self.len).unwrap_or_default()
    }
}

impl DataFile {
    pub fn open(path: &Path) -> Result<Self, DataError> {
        let file = File::open(path)?;
        let found = file.metadata()?.len();
        if found < HEADER as u64 {
            return Err(DataError::Truncated { expected: HEADER as u64, found });
        }
        // SAFETY: the mapping is read-only, and a data file is only ever created under a temporary name and
        // renamed into place, so nothing in this program writes to or shortens the mapped file.
        let map = unsafe { Mmap::map(&file)? };
        Self::from_map(map)
    }

    fn from_map(map: Mmap) -> Result<Self, DataError> {
        const BAD_HEADER: DataError = DataError::Damaged("header");
        const BAD_TABLE: DataError = DataError::Damaged("section table");
        if map.get(..8) != Some(&MAGIC[..]) {
            return Err(DataError::NotADataFile);
        }
        let version = u32_at(&map, 8).ok_or(BAD_HEADER)?;
        if version != FORMAT_VERSION {
            return Err(DataError::Version { found: version });
        }
        let word = |at| u64_at(&map, at).ok_or(BAD_HEADER);
        if word(56)? != xxh3_64(&map[..56]) {
            return Err(BAD_HEADER);
        }
        let (expected, found) = (word(16)?, map.len() as u64);
        if found < expected {
            return Err(DataError::Truncated { expected, found });
        }
        if found > expected {
            return Err(DataError::Damaged("extra bytes at the end"));
        }
        let table_at = usize::try_from(word(24)?).map_err(|_| BAD_HEADER)?;
        let table = map.get(table_at..).ok_or(BAD_HEADER)?;
        if word(32)? != xxh3_64(table) {
            return Err(BAD_TABLE);
        }
        let count = u32_at(&map, 12).ok_or(BAD_HEADER)? as usize;
        let pages = table_at.checked_sub(HEADER).ok_or(BAD_HEADER)?.div_ceil(PAGE);
        let entries_len = count.checked_mul(ENTRY).ok_or(BAD_TABLE)?;
        if table.len().checked_sub(entries_len) != Some(pages * 8) {
            return Err(BAD_TABLE);
        }
        let mut entries = Vec::with_capacity(count);
        for raw in table[..entries_len].as_chunks::<ENTRY>().0 {
            let field = |at| u64_at(raw, at).and_then(|v| usize::try_from(v).ok()).ok_or(BAD_TABLE);
            let (section, at, len) = (u32_at(raw, 0).ok_or(BAD_TABLE)?, field(8)?, field(16)?);
            if at < HEADER || at.checked_add(len).is_none_or(|end| end > table_at) {
                return Err(BAD_TABLE);
            }
            entries.push(Entry { section, at, len });
        }
        let checked = (0..pages.div_ceil(64)).map(|_| AtomicU64::new(0)).collect();
        let sums_at = table_at + entries_len;
        let text = Mutex::default();
        Ok(DataFile { inner: Arc::new(Inner { map, entries, table_at, sums_at, checked, text }) })
    }

    fn entry(&self, section: Section) -> Result<&Entry, DataError> {
        let found = self.inner.entries.iter().find(|e| e.section == section as u32);
        found.ok_or(DataError::MissingSection(section))
    }

    pub fn section_len(&self, section: Section) -> Result<u64, DataError> {
        Ok(self.entry(section)?.len as u64)
    }

    /// Part of a section. Only the pages it touches are checked.
    pub fn bytes(&self, section: Section, at: u64, len: usize) -> Result<&[u8], DataError> {
        let entry = self.entry(section)?;
        let at = usize::try_from(at).map_err(|_| DataError::OutOfRange)?;
        if at.checked_add(len).is_none_or(|end| end > entry.len) {
            return Err(DataError::OutOfRange);
        }
        self.checked_range(entry.at + at, len)
    }

    /// A whole section. Checks all of it, so it is meant for the small ones.
    pub fn section(&self, section: Section) -> Result<SectionBytes, DataError> {
        let entry = self.entry(section)?;
        self.checked_range(entry.at, entry.len)?;
        Ok(SectionBytes { file: self.clone(), at: entry.at, len: entry.len })
    }

    /// `at..at + len` lies between the header and the table: entries were validated on open.
    fn checked_range(&self, at: usize, len: usize) -> Result<&[u8], DataError> {
        let inner = &*self.inner;
        if len == 0 {
            return Ok(&[]);
        }
        for page in (at - HEADER) / PAGE..=(at + len - 1 - HEADER) / PAGE {
            let (word, bit) = (&inner.checked[page / 64], 1u64 << (page % 64));
            // Relaxed: the bit only says that immutable bytes were already compared.
            if word.load(Ordering::Relaxed) & bit != 0 {
                continue;
            }
            let start = HEADER + page * PAGE;
            let bytes = &inner.map[start..(start + PAGE).min(inner.table_at)];
            if u64_at(&inner.map, inner.sums_at + page * 8) != Some(xxh3_64(bytes)) {
                return Err(DataError::Damaged("page checksum"));
            }
            word.fetch_or(bit, Ordering::Relaxed);
        }
        inner.map.get(at..at + len).ok_or(DataError::OutOfRange)
    }

    /// Size of the global text space, in bytes.
    pub fn text_len(&self) -> Result<u64, DataError> {
        u64_at(self.bytes(Section::TextIndex, 0, 8)?, 0).ok_or(DataError::OutOfRange)
    }

    /// The exact text written at `at`.
    pub fn text(&self, at: u64, len: u32) -> Result<String, DataError> {
        String::from_utf8(self.packed(at, len)?).map_err(|_| DataError::OutOfRange)
    }

    /// The exact bytes written at `at` of the text space, which also holds the records of the norms.
    pub fn packed(&self, at: u64, len: u32) -> Result<Vec<u8>, DataError> {
        let total = self.text_len()?;
        let end = at.checked_add(len.into()).filter(|end| *end <= total).ok_or(DataError::OutOfRange)?;
        let mut out = Vec::with_capacity(len as usize);
        let mut from = at;
        while from < end {
            let number = from / TEXT_BLOCK as u64;
            let base = number * TEXT_BLOCK as u64;
            let block = self.text_block(number, (total - base).min(TEXT_BLOCK as u64) as usize)?;
            let stop = end.min(base + block.len() as u64);
            out.extend_from_slice(&block[(from - base) as usize..(stop - base) as usize]);
            from = stop;
        }
        Ok(out)
    }

    /// Block `number`, guaranteed to hold exactly `expected` bytes.
    fn text_block(&self, number: u64, expected: usize) -> Result<Arc<Vec<u8>>, DataError> {
        const BAD_BLOCK: DataError = DataError::Damaged("text block");
        // A panic while the lock was held cannot leave a wrong block in the cache: blocks go in complete.
        let mut cache = self.inner.text.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(i) = cache.blocks.iter().position(|(n, _)| *n == number) {
            let hit = cache.blocks.remove(i).ok_or(BAD_BLOCK)?;
            let block = hit.1.clone();
            cache.blocks.push_back(hit);
            return Ok(block);
        }
        let bounds = self.bytes(Section::TextIndex, 8 + number * 8, 16)?;
        let (from, to) = (u64_at(bounds, 0).ok_or(BAD_BLOCK)?, u64_at(bounds, 8).ok_or(BAD_BLOCK)?);
        let packed_len = to.checked_sub(from).and_then(|n| usize::try_from(n).ok()).ok_or(BAD_BLOCK)?;
        let packed = self.bytes(Section::TextBlocks, from, packed_len)?;
        if cache.decompressor.is_none() {
            let dictionary = self.section(Section::TextDictionary)?;
            cache.decompressor = Some(zstd::bulk::Decompressor::with_dictionary(dictionary.as_ref())?);
        }
        let decompressor = cache.decompressor.as_mut().ok_or(BAD_BLOCK)?;
        let raw = decompressor.decompress(packed, expected).map_err(|_| BAD_BLOCK)?;
        if raw.len() != expected {
            return Err(BAD_BLOCK);
        }
        let block = Arc::new(raw);
        if cache.blocks.len() == CACHED_BLOCKS {
            cache.blocks.pop_front();
        }
        cache.blocks.push_back((number, block.clone()));
        Ok(block)
    }
}

#[cfg(test)]
mod tests;
