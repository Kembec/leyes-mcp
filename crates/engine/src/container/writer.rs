//! Writing a data file, and the dictionary that primes its text compression.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use xxhash_rust::xxh3::xxh3_64;

use super::{DataError, Section, ENTRY, FORMAT_VERSION, HEADER, MAGIC, PAGE, TEXT_BLOCK};

const TEXT_LEVEL: i32 = 19;

/// Writes a data file from start to end, holding one page and one text block in memory.
///
/// Sections are written one after another: [`DataWriter::begin`], then `write_all`. Text goes through
/// [`DataWriter::push_text`], all of it before any other section begins or after the previous one is complete.
/// The file appears under its name only when [`DataWriter::finish`] succeeds.
pub struct DataWriter {
    file: File,
    temporary: PathBuf,
    target: PathBuf,
    page: Vec<u8>,
    sums: Vec<u64>,
    /// Bytes of sections written so far.
    written: u64,
    entries: Vec<(Section, u64)>,
    dictionary: Vec<u8>,
    compressor: zstd::bulk::Compressor<'static>,
    block: Vec<u8>,
    text_len: u64,
    block_ends: Vec<u64>,
    finished: bool,
}

impl DataWriter {
    /// `dictionary` primes text compression: see [`train_dictionary`]. It may be empty.
    pub fn create(target: &Path, dictionary: Vec<u8>) -> Result<Self, DataError> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let mut name = target.file_name().ok_or(DataError::Misuse("the path has no file name"))?.to_owned();
        name.push(format!(".tmp-{}-{serial}", std::process::id()));
        let temporary = target.with_file_name(name);
        let compressor = zstd::bulk::Compressor::with_dictionary(TEXT_LEVEL, &dictionary)?;
        let file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        let mut writer = DataWriter {
            file,
            temporary,
            target: target.to_owned(),
            page: Vec::with_capacity(PAGE),
            sums: Vec::new(),
            written: 0,
            entries: Vec::new(),
            dictionary,
            compressor,
            block: Vec::with_capacity(TEXT_BLOCK),
            text_len: 0,
            block_ends: Vec::new(),
            finished: false,
        };
        writer.file.write_all(&[0; HEADER])?;
        Ok(writer)
    }

    /// Closes the current section and opens another one.
    pub fn begin(&mut self, section: Section) -> Result<(), DataError> {
        if matches!(section, Section::TextBlocks | Section::TextIndex | Section::TextDictionary) {
            return Err(DataError::Misuse("text sections are written by push_text"));
        }
        self.open(section)
    }

    fn open(&mut self, section: Section) -> Result<(), DataError> {
        if self.entries.iter().any(|(s, _)| *s == section) {
            return Err(DataError::Misuse("section written twice"));
        }
        self.close_text()?;
        self.entries.push((section, self.written));
        Ok(())
    }

    /// Bytes written so far to the current section.
    pub fn section_position(&self) -> u64 {
        self.entries.last().map_or(0, |(_, at)| self.written - at)
    }

    /// Appends to the global text space and returns where the text starts.
    pub fn push_text(&mut self, text: &str) -> Result<u64, DataError> {
        self.push_packed(text.as_bytes())
    }

    /// Like [`DataWriter::push_text`], for a record that is not text.
    pub fn push_packed(&mut self, bytes: &[u8]) -> Result<u64, DataError> {
        if !self.in_text() {
            self.open(Section::TextBlocks)?;
        }
        let at = self.text_len;
        let mut rest = bytes;
        while !rest.is_empty() {
            let (now, later) = rest.split_at(rest.len().min(TEXT_BLOCK - self.block.len()));
            self.block.extend_from_slice(now);
            rest = later;
            if self.block.len() == TEXT_BLOCK {
                self.flush_block()?;
            }
        }
        self.text_len += bytes.len() as u64;
        Ok(at)
    }

    fn in_text(&self) -> bool {
        matches!(self.entries.last(), Some((Section::TextBlocks, _)))
    }

    fn flush_block(&mut self) -> Result<(), DataError> {
        let packed = self.compressor.compress(&self.block)?;
        self.append(&packed)?;
        self.block_ends.push(self.section_position());
        self.block.clear();
        Ok(())
    }

    fn close_text(&mut self) -> Result<(), DataError> {
        if !self.in_text() {
            return Ok(());
        }
        if !self.block.is_empty() {
            self.flush_block()?;
        }
        self.entries.push((Section::TextIndex, self.written));
        self.append(&self.text_len.to_le_bytes())?;
        self.append(&0u64.to_le_bytes())?;
        for end in std::mem::take(&mut self.block_ends) {
            self.append(&end.to_le_bytes())?;
        }
        self.entries.push((Section::TextDictionary, self.written));
        let dictionary = std::mem::take(&mut self.dictionary);
        self.append(&dictionary)?;
        Ok(())
    }

    fn append(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        self.written += bytes.len() as u64;
        while !bytes.is_empty() {
            let (now, later) = bytes.split_at(bytes.len().min(PAGE - self.page.len()));
            self.page.extend_from_slice(now);
            bytes = later;
            if self.page.len() == PAGE {
                self.flush_page()?;
            }
        }
        Ok(())
    }

    fn flush_page(&mut self) -> io::Result<()> {
        self.sums.push(xxh3_64(&self.page));
        self.file.write_all(&self.page)?;
        self.page.clear();
        Ok(())
    }

    /// Writes the table and the header, and gives the file its name.
    pub fn finish(mut self) -> Result<(), DataError> {
        self.close_text()?;
        if !self.page.is_empty() {
            self.flush_page()?;
        }
        let mut table = Vec::with_capacity(self.entries.len() * ENTRY + self.sums.len() * 8);
        for (i, (section, at)) in self.entries.iter().enumerate() {
            let end = self.entries.get(i + 1).map_or(self.written, |next| next.1);
            table.extend_from_slice(&(*section as u64).to_le_bytes());
            table.extend_from_slice(&(at + HEADER as u64).to_le_bytes());
            table.extend_from_slice(&(end - at).to_le_bytes());
        }
        self.sums.iter().for_each(|sum| table.extend_from_slice(&sum.to_le_bytes()));
        self.file.write_all(&table)?;

        let table_at = HEADER as u64 + self.written;
        let mut header = [0u8; HEADER];
        header[..8].copy_from_slice(&MAGIC);
        header[8..12].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
        header[12..16].copy_from_slice(&(self.entries.len() as u32).to_le_bytes());
        header[16..24].copy_from_slice(&(table_at + table.len() as u64).to_le_bytes());
        header[24..32].copy_from_slice(&table_at.to_le_bytes());
        header[32..40].copy_from_slice(&xxh3_64(&table).to_le_bytes());
        let sum = xxh3_64(&header[..56]);
        header[56..].copy_from_slice(&sum.to_le_bytes());
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header)?;
        self.file.sync_all()?;
        fs::rename(&self.temporary, &self.target)?;
        self.finished = true;
        Ok(())
    }
}

/// Writes to the section opened by [`DataWriter::begin`].
impl Write for DataWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.entries.is_empty() || self.in_text() {
            return Err(io::Error::other("no section is open for writing"));
        }
        self.append(bytes)?;
        Ok(bytes.len())
    }

    /// Pages reach the disk when they fill up and on `finish`.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for DataWriter {
    fn drop(&mut self) {
        if !self.finished {
            // Nothing to do if it fails: the leftover never has the name of a data file.
            let _ = fs::remove_file(&self.temporary);
        }
    }
}

/// Builds a compression dictionary with the passages that repeat most across `samples`.
pub fn train_dictionary(samples: &[&str], max_len: usize) -> Vec<u8> {
    // Too few samples to learn from is not an error: compression just goes without a dictionary.
    zstd::dict::from_samples(samples, max_len).unwrap_or_default()
}
