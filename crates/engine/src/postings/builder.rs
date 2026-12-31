//! Building the search lists with bounded memory: postings are sorted in runs on disk and merged at the end.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bitpacking::{BitPacker, BitPacker4x};
use fst::MapBuilder;

use super::{packed_len, BLOCK, BLOCK_ENTRY, END, LIST_HEADER};
use crate::container::{DataError, DataWriter, Section};

const RECORD: usize = 9;

/// Term number, document, impact.
type Posting = (u32, u32, u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostingsStats {
    pub terms: u64,
    pub postings: u64,
}

/// Collects postings and writes the `Terms` and `Postings` sections.
///
/// Holds the vocabulary and at most `capacity` postings (12 bytes each) in memory.
pub struct PostingsBuilder {
    vocabulary: HashMap<String, u32>,
    buffer: Vec<Posting>,
    capacity: usize,
    runs: Vec<Run>,
    directory: PathBuf,
}

/// A sorted file of postings, deleted when dropped.
struct Run {
    path: PathBuf,
}

impl Drop for Run {
    fn drop(&mut self) {
        // A leftover in the temporary directory is harmless.
        let _ = fs::remove_file(&self.path);
    }
}

impl PostingsBuilder {
    /// `directory` receives the sorted runs, and is left as it was.
    pub fn new(directory: &Path, capacity: usize) -> Self {
        PostingsBuilder {
            vocabulary: HashMap::new(),
            buffer: Vec::new(),
            capacity: capacity.max(1),
            runs: Vec::new(),
            directory: directory.to_owned(),
        }
    }

    /// Records a term in a document, in any order. If the pair repeats, the highest impact stays.
    pub fn add(&mut self, doc: u32, term: &str, impact: u8) -> Result<(), DataError> {
        if doc == END {
            return Err(DataError::Misuse("document number out of range"));
        }
        let id = match self.vocabulary.get(term) {
            Some(id) => *id,
            None => {
                let id = u32::try_from(self.vocabulary.len())
                    .map_err(|_| DataError::Misuse("too many terms"))?;
                self.vocabulary.insert(term.to_owned(), id);
                id
            }
        };
        self.buffer.push((id, doc, impact));
        if self.buffer.len() >= self.capacity {
            self.spill()?;
        }
        Ok(())
    }

    fn spill(&mut self) -> Result<(), DataError> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let path = self.directory.join(format!("postings-{}-{serial}.run", std::process::id()));
        self.buffer.sort_unstable();
        let file = OpenOptions::new().write(true).create_new(true).open(&path)?;
        self.runs.push(Run { path });
        let mut out = BufWriter::with_capacity(1 << 16, file);
        for (term, doc, impact) in self.buffer.drain(..) {
            let mut record = [impact; RECORD];
            record[..4].copy_from_slice(&term.to_le_bytes());
            record[4..8].copy_from_slice(&doc.to_le_bytes());
            out.write_all(&record)?;
        }
        out.flush()?;
        Ok(())
    }

    /// Merges everything into `writer`, one list in memory at a time.
    pub fn finish(mut self, writer: &mut DataWriter) -> Result<PostingsStats, DataError> {
        self.buffer.sort_unstable();
        let mut merge = Merge::new(&self.runs, std::mem::take(&mut self.buffer))?;
        let mut offsets = vec![0u64; self.vocabulary.len()];
        let mut stats = PostingsStats { terms: offsets.len() as u64, postings: 0 };
        let (mut docs, mut impacts) = (Vec::new(), Vec::new());
        writer.begin(Section::Postings)?;
        let mut pending = merge.next()?;
        while let Some((term, ..)) = pending {
            docs.clear();
            impacts.clear();
            while let Some((_, doc, impact)) = pending.filter(|next| next.0 == term) {
                // Sorted by impact within a document: the last one is the highest.
                if docs.last() == Some(&doc) {
                    impacts.pop();
                } else {
                    docs.push(doc);
                }
                impacts.push(impact);
                pending = merge.next()?;
            }
            offsets[term as usize] = writer.section_position();
            stats.postings += docs.len() as u64;
            writer.write_all(&encode_list(&docs, &impacts)?)?;
        }

        let mut terms: Vec<(String, u32)> = std::mem::take(&mut self.vocabulary).into_iter().collect();
        terms.sort_unstable();
        writer.begin(Section::Terms)?;
        let mut map = MapBuilder::new(writer).map_err(term_error)?;
        for (term, id) in &terms {
            map.insert(term, offsets[*id as usize]).map_err(term_error)?;
        }
        map.finish().map_err(term_error)?;
        Ok(stats)
    }
}

fn term_error(e: fst::Error) -> DataError {
    match e {
        fst::Error::Io(e) => DataError::Io(e),
        other => DataError::Io(io::Error::other(other)),
    }
}

struct Merge {
    readers: Vec<BufReader<File>>,
    memory: std::vec::IntoIter<Posting>,
    /// Next posting of each source; the source after the last reader is `memory`.
    heads: BinaryHeap<Reverse<(Posting, usize)>>,
}

impl Merge {
    fn new(runs: &[Run], memory: Vec<Posting>) -> Result<Self, DataError> {
        let readers = runs
            .iter()
            .map(|run| Ok(BufReader::with_capacity(1 << 16, File::open(&run.path)?)))
            .collect::<io::Result<Vec<_>>>()?;
        let mut merge = Merge { readers, memory: memory.into_iter(), heads: BinaryHeap::new() };
        for source in 0..=merge.readers.len() {
            merge.advance(source)?;
        }
        Ok(merge)
    }

    fn advance(&mut self, source: usize) -> Result<(), DataError> {
        let next = match self.readers.get_mut(source) {
            Some(reader) => read_record(reader)?,
            None => self.memory.next(),
        };
        self.heads.extend(next.map(|posting| Reverse((posting, source))));
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Posting>, DataError> {
        let Some(Reverse((posting, source))) = self.heads.pop() else { return Ok(None) };
        self.advance(source)?;
        Ok(Some(posting))
    }
}

fn read_record(reader: &mut impl Read) -> io::Result<Option<Posting>> {
    let mut record = [0u8; RECORD];
    match reader.read_exact(&mut record) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let [t0, t1, t2, t3, d0, d1, d2, d3, impact] = record;
    Ok(Some((u32::from_le_bytes([t0, t1, t2, t3]), u32::from_le_bytes([d0, d1, d2, d3]), impact)))
}

/// `docs` is strictly increasing and as long as `impacts`.
fn encode_list(docs: &[u32], impacts: &[u8]) -> Result<Vec<u8>, DataError> {
    const TOO_LONG: DataError = DataError::Misuse("search list over 4 GB");
    let packer = BitPacker4x::new();
    let mut table = Vec::with_capacity(docs.len().div_ceil(BLOCK) * BLOCK_ENTRY);
    let mut body = Vec::with_capacity(docs.len() * 2);
    let mut base = 0;
    for (docs, impacts) in docs.chunks(BLOCK).zip(impacts.chunks(BLOCK)) {
        let last = docs.last().copied().unwrap_or(base);
        let at = u32::try_from(body.len()).map_err(|_| TOO_LONG)?;
        let mut bits = 0;
        if docs.len() == BLOCK {
            bits = packer.num_bits_sorted(base, docs);
            let start = body.len();
            body.resize(start + packed_len(bits), 0);
            packer.compress_sorted(base, docs, &mut body[start..], bits);
            body.extend_from_slice(impacts);
        } else {
            let mut previous = base;
            for (doc, impact) in docs.iter().zip(impacts) {
                write_varint(&mut body, doc - previous);
                body.push(*impact);
                previous = *doc;
            }
        }
        table.extend_from_slice(&last.to_le_bytes());
        table.extend_from_slice(&at.to_le_bytes());
        table.extend_from_slice(&[bits, impacts.iter().copied().max().unwrap_or(0)]);
        base = last;
    }
    let len = u32::try_from(LIST_HEADER + table.len() + body.len()).map_err(|_| TOO_LONG)?;
    let mut list = Vec::with_capacity(len as usize);
    list.extend_from_slice(&len.to_le_bytes());
    list.extend_from_slice(&(docs.len() as u32).to_le_bytes());
    list.push(impacts.iter().copied().max().unwrap_or(0));
    list.extend_from_slice(&table);
    list.extend_from_slice(&body);
    Ok(list)
}

fn write_varint(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}
