//! Files on disk: compressed JSON lines, written atomically or appended one frame at a time
//! with a length checkpoint so that a killed process never leaves a torn file behind.
use anyhow::{Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

const LEVEL: i32 = 9;

pub struct Layout {
    pub data: PathBuf,
}

impl Layout {
    pub fn state(&self) -> PathBuf {
        self.data.join("norm/_state/elperuano")
    }
    pub fn index(&self) -> PathBuf {
        self.state().join("index")
    }
    pub fn texts(&self) -> PathBuf {
        self.state().join("text")
    }
    pub fn records(&self) -> PathBuf {
        self.data.join("norm/elperuano")
    }
    pub fn coverage(&self) -> PathBuf {
        self.data.join("coverage")
    }

    /// Held for the life of the process: only one crawler may talk to the site.
    pub fn lock(&self) -> Result<File> {
        fs::create_dir_all(self.state())?;
        let file = File::create(self.state().join("lock"))?;
        file.try_lock().context("another ingest process is running")?;
        Ok(file)
    }
}

/// Calls `each` for every line of a `.zst` JSON-lines file, without loading it whole.
pub fn read_lines<T: DeserializeOwned>(path: &Path, mut each: impl FnMut(T)) -> Result<()> {
    let decoder = zstd::stream::read::Decoder::new(File::open(path)?)?;
    for line in BufReader::new(decoder).lines() {
        let line = line.with_context(|| path.display().to_string())?;
        each(serde_json::from_str(&line).with_context(|| path.display().to_string())?);
    }
    Ok(())
}

/// Sorted `.jsonl.zst` files of a directory; a missing directory is empty.
pub fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.to_string_lossy().ends_with(".jsonl.zst") {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// Writes to a temporary file that replaces `path` only on `finish`.
pub struct Atomic {
    encoder: zstd::stream::write::Encoder<'static, BufWriter<File>>,
    temp: PathBuf,
    path: PathBuf,
}

impl Atomic {
    pub fn create(path: &Path) -> Result<Atomic> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Per process, so an offline build never collides with the one of a running crawl.
        let temp = path.with_extension(format!("tmp{}", std::process::id()));
        let file = BufWriter::new(File::create(&temp)?);
        let encoder = zstd::stream::write::Encoder::new(file, LEVEL)?;
        Ok(Atomic { encoder, temp, path: path.to_path_buf() })
    }

    pub fn push<T: Serialize>(&mut self, item: &T) -> Result<()> {
        serde_json::to_writer(&mut self.encoder, item)?;
        self.encoder.write_all(b"\n")?;
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        self.encoder.finish()?.into_inner()?.sync_all()?;
        fs::rename(self.temp, self.path)?;
        Ok(())
    }
}

/// Drops whatever was written after the last checkpoint. Only for the lock holder.
pub fn recover(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let good = checkpoint(path);
    let file = OpenOptions::new().write(true).open(path)?;
    if file.metadata()?.len() > good {
        eprintln!("recovering {}: truncating to {good} bytes", path.display());
        file.set_len(good)?;
    }
    Ok(())
}

fn checkpoint(path: &Path) -> u64 {
    fs::read_to_string(path.with_extension("len")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// Reads an appended file up to its checkpoint, safe while another process is appending.
pub fn read_checkpointed<T: DeserializeOwned>(path: &Path, mut each: impl FnMut(T)) -> Result<()> {
    let limited = std::io::Read::take(File::open(path)?, checkpoint(path));
    let decoder = zstd::stream::read::Decoder::new(limited)?;
    for line in BufReader::new(decoder).lines() {
        let line = line.with_context(|| path.display().to_string())?;
        each(serde_json::from_str(&line).with_context(|| path.display().to_string())?);
    }
    Ok(())
}

pub fn append<T: Serialize>(path: &Path, item: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut line = serde_json::to_vec(item)?;
    line.push(b'\n');
    let frame = zstd::encode_all(line.as_slice(), LEVEL)?;
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(&frame)?;
    let mark = path.with_extension("len");
    let temp = path.with_extension("len.tmp");
    fs::write(&temp, file.metadata()?.len().to_string())?;
    fs::rename(temp, mark)?;
    Ok(())
}
