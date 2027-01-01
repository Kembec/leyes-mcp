//! Metadata of every device, one file per calendar month of publication.
use crate::clock::Month;
use crate::http::{Client, BASE};
use crate::store::{self, Atomic, Layout};
use crate::stream;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

pub const PAGE: usize = 100;
/// The site does not paginate past this many results per query.
const CAP: usize = 10_000;
/// Nothing is published before this year (queries for earlier dates return zero).
pub const FLOOR: Month = Month { year: 2006, month: 1 };

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Hit {
    pub op: String,
    /// `yyyy-mm-dd`, null when the source gives none.
    pub date: Option<String>,
    pub kind: String,
    pub number: String,
    pub title: String,
    pub sector: String,
    pub issuer: String,
}

impl Hit {
    pub fn has_number(&self) -> bool {
        self.number.bytes().any(|b| b.is_ascii_digit())
    }
}

pub struct Page {
    pub total: usize,
    pub hits: Vec<Hit>,
}

pub fn iso_date(raw: &str) -> Option<String> {
    (raw.len() == 8 && raw.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("{}-{}-{}", &raw[..4], &raw[4..6], &raw[6..]))
}

pub fn parse_page(body: &str) -> Result<Page> {
    let data = stream::route_data(body, "routes/_index")?;
    let results = &data["results"];
    let total = results["totalHits"].as_u64().context("totalHits missing")? as usize;
    let mut hits = Vec::new();
    for raw in results["hits"].as_array().context("hits missing")? {
        let field = |name: &str| raw.get(name).and_then(Value::as_str).unwrap_or("").trim().to_string();
        let op = field("op");
        // The code goes into a URL and a file: anything unexpected is skipped.
        if op.is_empty() || !op.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            continue;
        }
        hits.push(Hit {
            op,
            date: iso_date(&field("fechaPublicacion")),
            kind: field("tipoDispositivo"),
            number: field("numeroDispositivo"),
            title: field("sumilla"),
            sector: field("sector"),
            issuer: field("distributor"),
        });
    }
    Ok(Page { total, hits })
}

fn url(month: Month, start: usize) -> String {
    let key = month.key();
    format!(
        "{BASE}/_root.data?tipoPublicacion=NL&fechaIni={key}01&fechaFin={key}{:02}&start={start}&paginatedBy={PAGE}&_routes=routes%2F_index",
        month.last_day()
    )
}

/// Pages of one month go to a `.part` file, one line per page; the month file appears only
/// when all are in.
pub fn fetch_month(client: &mut Client, layout: &Layout, month: Month, refresh: bool) -> Result<()> {
    let done = layout.index().join(format!("{}.jsonl.zst", month.key()));
    if done.exists() && !refresh {
        return Ok(());
    }
    fs::create_dir_all(layout.index())?;
    let part = layout.index().join(format!("{}.part", month.key()));
    if refresh && done.exists() {
        let _ = fs::remove_file(&part);
    }
    let mut start = resume_part(&part)? * PAGE;
    let mut file = OpenOptions::new().create(true).append(true).open(&part)?;
    let total = loop {
        let page = parse_page(&client.get_data(&url(month, start))?)?;
        if page.total > CAP {
            bail!("{} has {} results, over the pagination cap", month.key(), page.total);
        }
        let mut line = serde_json::to_vec(&page.hits)?;
        line.push(b'\n');
        file.write_all(&line)?;
        start += PAGE;
        if start >= page.total {
            break page.total;
        }
    };
    let stored = merge(&part, &done)?;
    fs::remove_file(&part)?;
    println!("index {} listed={total} stored={stored} rate={:.2}/s", month.key(), client.rate());
    Ok(())
}

/// Writes the month file from the pages, keeping devices an earlier copy had.
pub fn merge(part: &Path, done: &Path) -> Result<usize> {
    let mut out = Atomic::create(done)?;
    let mut seen = HashSet::new();
    for line in BufReader::new(File::open(part)?).lines() {
        for hit in serde_json::from_str::<Vec<Hit>>(&line?)? {
            if seen.insert(hit.op.clone()) {
                out.push(&hit)?;
            }
        }
    }
    if done.exists() {
        let mut failure = None;
        store::read_lines::<Hit>(done, |hit| {
            if seen.insert(hit.op.clone()) {
                failure = failure.take().or(out.push(&hit).err());
            }
        })?;
        if let Some(e) = failure {
            return Err(e);
        }
    }
    out.finish()?;
    Ok(seen.len())
}

/// Drops a torn last line and returns how many whole pages are already on disk.
pub fn resume_part(part: &Path) -> Result<usize> {
    let Ok(bytes) = fs::read(part) else { return Ok(0) };
    let keep = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let pages = bytes[..keep].iter().filter(|b| **b == b'\n').count();
    OpenOptions::new().write(true).open(part)?.set_len(keep as u64)?;
    if pages > 0 {
        println!("resuming {} after {pages} pages", part.display());
    }
    Ok(pages)
}

/// Fetches `from` down to `to`, newest first.
pub fn fetch_range(client: &mut Client, layout: &Layout, from: Month, to: Month, refresh: bool) -> Result<()> {
    let mut month = from;
    while month >= to.max(FLOOR) {
        fetch_month(client, layout, month, refresh)?;
        month = month.previous();
    }
    Ok(())
}

/// Streams every stored hit, one month at a time.
pub fn for_each(layout: &Layout, mut each: impl FnMut(Hit)) -> Result<()> {
    for path in store::files(&layout.index())? {
        store::read_lines(&path, &mut each)?;
    }
    Ok(())
}
