//! Reader of the records and the coverage ledger of `docs/contract.md`.

use crate::record::{Candidate, Origin, TextAt};
use crate::sources::Loaded;
use anyhow::{Context, Result};
use leyes_engine::model::{parse_day, Have, Rank, Source, Status, TextQuality, NO_DATE};
use serde::Deserialize;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct Record {
    id: String,
    rank: String,
    number: String,
    title: String,
    issuer: Option<String>,
    jurisdiction: String,
    published: Option<String>,
    status: Option<String>,
    status_basis: Option<String>,
    consolidated: Option<bool>,
    source: String,
    source_url: String,
    retrieved_at: String,
    sha256: String,
    text_quality: String,
    text: Option<String>,
}

#[derive(Deserialize)]
struct Listed {
    id: String,
    rank: String,
    number: String,
    published: Option<String>,
    title: Option<String>,
    catalogue_url: String,
}

pub fn norms(root: &Path, out: &mut Loaded) -> Result<()> {
    for directory in children(root)?.into_iter().filter(|p| p.is_dir()) {
        for file in files(&directory)? {
            each_line(&file, |line| {
                match serde_json::from_str::<Record>(line).ok().and_then(candidate) {
                    Some(candidate) => out.candidates.push(candidate),
                    None => out.exclude("norm: record outside the contract"),
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

pub fn coverage(root: &Path, out: &mut Loaded) -> Result<()> {
    for file in files(root)? {
        let mut ranks = Vec::new();
        each_line(&file, |line| {
            match serde_json::from_str::<Listed>(line).ok().and_then(listed) {
                Some(candidate) => {
                    let slug = candidate.rank.slug().to_string();
                    if !ranks.contains(&slug) {
                        ranks.push(slug);
                    }
                    out.candidates.push(candidate);
                }
                None => out.exclude("coverage: line outside the contract"),
            }
            Ok(())
        })?;
        out.denominators.extend(ranks);
    }
    out.denominators.sort();
    out.denominators.dedup();
    Ok(())
}

fn day(text: Option<&str>) -> i32 {
    text.and_then(parse_day).unwrap_or(NO_DATE)
}

fn candidate(r: Record) -> Option<Candidate> {
    let basis = r.status_basis.unwrap_or_default();
    let claimed = r.status.as_deref().and_then(Status::from_slug).unwrap_or(Status::Unknown);
    let text = r.text.filter(|t| !t.trim().is_empty());
    let packed = match &text {
        Some(text) => TextAt::Packed(zstd::encode_all(text.as_bytes(), 3).ok()?),
        None => TextAt::None,
    };
    Some(Candidate {
        rank: Rank::from_slug(&r.rank)?,
        id: r.id,
        number: r.number,
        title: r.title,
        issuer: r.issuer.unwrap_or_default(),
        jurisdiction: r.jurisdiction,
        published: day(r.published.as_deref()),
        status: if basis.is_empty() { Status::Unknown } else { claimed },
        status_basis: basis,
        have: if text.is_some() { Have::Text } else { Have::Metadata },
        source: Source {
            name: r.source,
            url: r.source_url,
            retrieved: day(Some(&r.retrieved_at)),
            sha256: r.sha256,
            consolidated: r.consolidated,
            updated: NO_DATE,
            quality: if text.is_some() { TextQuality::from_slug(&r.text_quality)? } else { TextQuality::None },
        },
        origin: Origin::Published,
        volume: 0,
        text: packed,
        notes: Vec::new(),
    })
}

/// What we hold is decided by the texts themselves, so the `have` of the ledger is not read.
fn listed(l: Listed) -> Option<Candidate> {
    Some(Candidate {
        rank: Rank::from_slug(&l.rank)?,
        jurisdiction: l.id.split(':').next()?.to_string(),
        id: l.id,
        number: l.number,
        title: l.title.unwrap_or_default(),
        issuer: String::new(),
        published: day(l.published.as_deref()),
        status: Status::Unknown,
        status_basis: String::new(),
        have: Have::Missing,
        source: Source {
            name: "catalogue".into(),
            url: l.catalogue_url,
            retrieved: NO_DATE,
            sha256: String::new(),
            consolidated: None,
            updated: NO_DATE,
            quality: TextQuality::None,
        },
        origin: Origin::Published,
        volume: 0,
        text: TextAt::None,
        notes: Vec::new(),
    })
}

/// Entries of a directory in order; names that start with `_` are working state of the ingestion.
fn children(root: &Path) -> Result<Vec<PathBuf>> {
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if !entry.file_name().to_string_lossy().starts_with('_') {
            out.push(entry.path());
        }
    }
    out.sort();
    Ok(out)
}

fn files(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut found = children(directory)?;
    found.retain(|p| p.to_string_lossy().ends_with(".jsonl.zst"));
    Ok(found)
}

fn each_line(path: &Path, mut f: impl FnMut(&str) -> Result<()>) -> Result<()> {
    let name = || path.display().to_string();
    let decoder = zstd::Decoder::new(File::open(path).with_context(name)?)?;
    for line in BufReader::new(decoder).lines() {
        let line = line.with_context(name)?;
        if !line.trim().is_empty() {
            f(&line)?;
        }
    }
    Ok(())
}
