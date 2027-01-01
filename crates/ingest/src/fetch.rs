//! Device pages, fetched by priority and stored with their outcome so none is asked twice.
use crate::clock;
use crate::http::{Client, BASE};
use crate::index::{self, Hit};
use crate::norm;
use crate::store::{self, Layout};
use crate::stream;
use crate::text::{self, Extracted};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const ROUTE: &str = "routes/dispositivo.$tipoPublicacion.$op.($view)";
const DISK_CAP: u64 = 8 << 30;

#[derive(Debug, Serialize, Deserialize)]
pub struct Stored {
    pub op: String,
    pub retrieved_at: String,
    pub sha256: Option<String>,
    pub text: Option<String>,
    /// Why there is no text.
    pub reason: Option<String>,
}

pub fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Text priority: law rank, supreme decrees, ordinances. Everything else stays as metadata.
pub fn tier(rank: &str) -> Option<u8> {
    if norm::LAW_RANKS.contains(&rank) || rank == "ley_org" {
        return Some(1);
    }
    match rank {
        "ds" | "dsext" => Some(2),
        "ord_reg" | "ord_mun" => Some(3),
        _ => None,
    }
}

pub fn page_html(client: &mut Client, op: &str) -> Result<String> {
    let url = format!(
        "{BASE}/dispositivo/NL/{op}.data?_routes=routes%2Fdispositivo.%24tipoPublicacion.%24op.%28%24view%29"
    );
    let data = stream::route_data(&client.get_data(&url)?, ROUTE)?;
    Ok(data["htmlContent"].as_str().unwrap_or("").to_string())
}

/// Stores the sector code to entity name table, needed when a listing entry has no issuer.
pub fn entities(client: &mut Client, layout: &Layout) -> Result<()> {
    let path = layout.state().join("entities.json");
    if path.exists() {
        return Ok(());
    }
    let data = client.get_data(&format!("{BASE}/_root.data?_routes=root"))?;
    let mut root = stream::route_data(&data, "root")?;
    let mut map = HashMap::new();
    for entry in root["entities"].take().as_array().into_iter().flatten() {
        if let (Some(value), Some(label)) = (entry["value"].as_str(), entry["label"].as_str()) {
            map.insert(value.to_string(), label.to_string());
        }
    }
    if map.is_empty() {
        bail!("no entities in the answer");
    }
    std::fs::write(&path, serde_json::to_string(&map)?)?;
    Ok(())
}

fn done_ops(layout: &Layout) -> Result<HashSet<String>> {
    let mut done = HashSet::new();
    for path in store::files(&layout.texts())? {
        store::recover(&path)?;
        store::read_lines::<Stored>(&path, |s| {
            done.insert(s.op);
        })?;
    }
    Ok(done)
}

fn disk_used(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => disk_used(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

pub struct Selection {
    pub tiers: Vec<u8>,
    /// Oldest publication date (`yyyy-mm-dd`) fetched for tiers 2 and 3.
    pub since: String,
    /// Restrict to one publication year.
    pub year: Option<String>,
}

fn pending(layout: &Layout, wanted: u8, sel: &Selection, done: &HashSet<String>) -> Result<Vec<Hit>> {
    let mut out = Vec::new();
    index::for_each(layout, |hit| {
        let date = hit.date.as_deref().unwrap_or("");
        // Without kind nor number only its text tells what it is, and some are legislative decrees.
        let unnamed = hit.kind.trim().is_empty() && !hit.has_number();
        let priority = if unnamed { Some(1) } else { tier(norm::rank(&hit.kind, &hit.issuer)) };
        let selected = priority == Some(wanted)
            && (wanted == 1 || date >= sel.since.as_str())
            && sel.year.as_deref().is_none_or(|y| date.starts_with(y))
            && !done.contains(&hit.op);
        if selected {
            out.push(hit);
        }
    })?;
    out.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.op.cmp(&b.op)));
    Ok(out)
}

/// Fetches what is pending, tier by tier; `after_tier` runs once each tier is complete.
pub fn run(
    client: &mut Client,
    layout: &Layout,
    sel: &Selection,
    mut after_tier: impl FnMut() -> Result<()>,
) -> Result<()> {
    let mut done = done_ops(layout)?;
    for &t in &sel.tiers {
        let queue = pending(layout, t, sel, &done)?;
        println!("tier {t}: {} pending", queue.len());
        for (i, hit) in queue.iter().enumerate() {
            let stored = fetch_one(client, &hit.op)?;
            let year = hit.date.as_deref().and_then(|d| d.get(..4)).unwrap_or("undated");
            store::append(&layout.texts().join(format!("{year}.jsonl.zst")), &stored)?;
            done.insert(hit.op.clone());
            if (i + 1) % 100 == 0 || i + 1 == queue.len() {
                let date = hit.date.as_deref().unwrap_or("?");
                println!("tier {t}: {}/{} at {date} rate={:.2}/s", i + 1, queue.len(), client.rate());
                if disk_used(&layout.data) > DISK_CAP {
                    bail!("STOP: data directory is over the 8 GB cap");
                }
            }
        }
        after_tier()?;
    }
    Ok(())
}

fn fetch_one(client: &mut Client, op: &str) -> Result<Stored> {
    let (text, reason) = match text::extract(&page_html(client, op)?) {
        Extracted::Text(t) => (Some(t), None),
        Extracted::Unusable(why) => (None, Some(why.to_string())),
    };
    Ok(Stored {
        op: op.to_string(),
        retrieved_at: clock::now_utc(),
        sha256: text.as_deref().map(sha256),
        text,
        reason,
    })
}

/// Refetches a spread sample of stored texts and checks each is literally on its page.
pub fn verify(client: &mut Client, layout: &Layout, size: usize, year: Option<&str>) -> Result<()> {
    let mut stored: Vec<(String, String)> = Vec::new();
    for path in store::files(&layout.texts())? {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if year.is_some_and(|y| !name.starts_with(y)) {
            continue;
        }
        store::read_lines::<Stored>(&path, |s| {
            if let Some(text) = s.text {
                stored.push((s.op, text));
            }
        })?;
    }
    stored.sort();
    let step = (stored.len() / size.max(1)).max(1);
    let (mut checked, mut literal) = (0, 0);
    for (op, saved) in stored.iter().step_by(step).take(size) {
        let ok = text::page_skeleton(&page_html(client, op)?).contains(&text::skeleton(saved));
        checked += 1;
        literal += usize::from(ok);
        println!("verify {op} chars={} literal={ok}", saved.chars().count());
    }
    println!("verify: {literal}/{checked} literal, out of {} stored texts", stored.len());
    if literal != checked {
        bail!("verbatim check failed");
    }
    Ok(())
}
