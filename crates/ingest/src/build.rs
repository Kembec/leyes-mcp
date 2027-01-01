//! Joins index and stored texts into contract records and the coverage ledger.
use crate::fetch::{tier, Stored};
use crate::index::{self, Hit};
use crate::store::{self, Atomic, Layout};
use crate::{clock::now_utc, http::BASE, legalize, norm};
use anyhow::Result;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

#[derive(Serialize)]
struct Record<'a> {
    id: &'a str,
    rank: &'a str,
    number: &'a str,
    title: &'a str,
    issuer: &'a str,
    jurisdiction: &'a str,
    published: Option<&'a str>,
    status: &'a str,
    status_basis: Option<&'a str>,
    consolidated: Option<bool>,
    source: &'a str,
    source_url: String,
    retrieved_at: &'a str,
    sha256: Option<&'a str>,
    text_quality: &'a str,
    text: Option<&'a str>,
}

#[derive(Serialize)]
struct Line<'a> {
    id: &'a str,
    rank: &'a str,
    number: &'a str,
    published: Option<&'a str>,
    title: &'a str,
    catalogue_url: &'a str,
    have: &'a str,
}

/// Norms the numbering implies but no official catalogue read so far lists. Not counted.
#[derive(Serialize)]
struct Unlisted {
    id: String,
    rank: &'static str,
    basis: &'static str,
}

struct Entry {
    rank: &'static str,
    number: String,
    base: String,
    hit: Hit,
}

fn entries(layout: &Layout) -> Result<Vec<Entry>> {
    let names: HashMap<String, String> = std::fs::read_to_string(layout.state().join("entities.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let printed = headings(layout)?;
    let mut out = Vec::new();
    index::for_each(layout, |mut hit| {
        if let Some((kind, number)) = printed.get(&hit.op) {
            // What the norm prints only completes the listing: another kind in the text is not this norm's heading.
            if hit.kind.trim().is_empty() || norm::fold(&hit.kind) == *kind {
                hit.kind = (*kind).to_string();
                hit.number.clone_from(number);
            }
        }
        if hit.issuer.is_empty() {
            hit.issuer = names.get(&hit.sector).cloned().unwrap_or_default();
        }
        let rank = norm::rank(&hit.kind, &hit.issuer);
        let number = norm::number(&hit.number);
        let base = norm::base_id(rank, &number, &hit.op);
        out.push(Entry { rank, number, base, hit });
    })?;
    out.sort_by(|a, b| a.hit.date.cmp(&b.hit.date).then_with(|| a.hit.op.cmp(&b.hit.op)));
    Ok(out)
}

/// Kind and number printed by the texts whose listing entry has no number.
fn headings(layout: &Layout) -> Result<HashMap<String, (&'static str, String)>> {
    let mut unnumbered = HashSet::new();
    index::for_each(layout, |hit| {
        if !hit.has_number() {
            unnumbered.insert(hit.op);
        }
    })?;
    let mut out = HashMap::new();
    for path in store::files(&layout.texts())? {
        store::read_checkpointed::<Stored>(&path, |s| {
            if !unnumbered.contains(&s.op) {
                return;
            }
            if let Some(heading) = s.text.as_deref().and_then(norm::heading) {
                out.insert(s.op, heading);
            }
        })?;
    }
    Ok(out)
}

/// Ids for `(base, date, op)`: colliding bases get the date, and the code if still equal.
pub fn identifiers<'a>(items: impl Iterator<Item = (&'a str, Option<&'a str>, &'a str)> + Clone) -> Vec<String> {
    let mut bases: HashMap<&str, u32> = HashMap::new();
    for (base, _, _) in items.clone() {
        *bases.entry(base).or_default() += 1;
    }
    let mut used = HashSet::new();
    items
        .map(|(base, date, op)| {
            let mut id = base.to_string();
            if bases[base] > 1 {
                id = format!("{id}:{}", date.unwrap_or("undated"));
            }
            if !used.insert(id.clone()) {
                id = format!("{id}:{op}");
                used.insert(id.clone());
            }
            id
        })
        .collect()
}

pub fn run(layout: &Layout, corpus: &Path) -> Result<()> {
    let entries = entries(layout)?;
    let ids = identifiers(entries.iter().map(|e| (e.base.as_str(), e.hit.date.as_deref(), e.hit.op.as_str())));
    let has_text = write_records(layout, &entries, &ids)?;
    write_coverage(layout, corpus, &entries, &ids, &has_text)
}

/// One record file per publication year, streamed from the matching text file.
fn write_records(layout: &Layout, entries: &[Entry], ids: &[String]) -> Result<HashSet<usize>> {
    let by_op: HashMap<&str, usize> = entries.iter().enumerate().map(|(i, e)| (e.hit.op.as_str(), i)).collect();
    let mut has_text = HashSet::new();
    for path in store::files(&layout.texts())? {
        let Some(name) = path.file_name() else { continue };
        let mut out = Atomic::create(&layout.records().join(name))?;
        let mut failure = None;
        store::read_checkpointed::<Stored>(&path, |s| {
            let Some(&i) = by_op.get(s.op.as_str()) else { return };
            let Some(text) = s.text.as_deref() else { return };
            if !has_text.insert(i) {
                return;
            }
            let e = &entries[i];
            let pushed = out.push(&Record {
                id: &ids[i],
                rank: e.rank,
                number: &e.hit.number,
                title: &e.hit.title,
                issuer: &e.hit.issuer,
                jurisdiction: norm::jurisdiction(e.rank, &e.hit.issuer),
                published: e.hit.date.as_deref(),
                status: "unknown",
                status_basis: None,
                consolidated: Some(false),
                source: "elperuano",
                source_url: format!("{BASE}/dispositivo/NL/{}", e.hit.op),
                retrieved_at: &s.retrieved_at,
                sha256: s.sha256.as_deref(),
                text_quality: "native",
                text: Some(text),
            });
            failure = failure.take().or(pushed.err());
        })?;
        if let Some(e) = failure {
            return Err(e);
        }
        out.finish()?;
    }
    Ok(has_text)
}

#[derive(Default, Serialize)]
struct Count {
    exist: usize,
    text: usize,
    metadata: usize,
    missing: usize,
    text_from_elperuano: usize,
    first: Option<String>,
    last: Option<String>,
}

fn write_coverage(
    layout: &Layout,
    corpus: &Path,
    entries: &[Entry],
    ids: &[String],
    has_text: &HashSet<usize>,
) -> Result<()> {
    let open = legalize::keys(corpus)?;
    let mut ranks: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, e) in entries.iter().enumerate() {
        ranks.entry(e.rank).or_default().push(i);
    }
    let mut summary: BTreeMap<&str, Count> = BTreeMap::new();
    for (rank, members) in ranks {
        let mut out = Atomic::create(&layout.coverage().join(format!("{rank}.jsonl.zst")))?;
        let count = summary.entry(rank).or_default();
        for i in members {
            let e = &entries[i];
            let from_open = tier(rank) == Some(1)
                && norm::match_key(rank, &e.number).and_then(|k| open.get(&k).copied()) == Some(true);
            let have = if has_text.contains(&i) || from_open { "text" } else { "metadata" };
            count.exist += 1;
            count.text += usize::from(have == "text");
            count.metadata += usize::from(have == "metadata");
            count.text_from_elperuano += usize::from(has_text.contains(&i));
            if let Some(date) = &e.hit.date {
                count.first = count.first.take().filter(|f| f <= date).or_else(|| Some(date.clone()));
                count.last = count.last.take().filter(|l| l >= date).or_else(|| Some(date.clone()));
            }
            out.push(&Line {
                id: &ids[i],
                rank,
                number: &e.hit.number,
                published: e.hit.date.as_deref(),
                title: &e.hit.title,
                catalogue_url: &format!("{BASE}/dispositivo/NL/{}", e.hit.op),
                have,
            })?;
        }
        out.finish()?;
    }
    write_unlisted(layout, entries)?;
    let report = serde_json::json!({
        "cut": now_utc(),
        "denominator": "El Peruano listing only; the Congress catalogue (since 1904) has not been read",
        "index": {
            "total": entries.len(),
            "first": entries.iter().find_map(|e| e.hit.date.as_deref()),
            "last": entries.iter().rev().find_map(|e| e.hit.date.as_deref()),
        },
        "ranks": summary,
    });
    let text = serde_json::to_string_pretty(&report)?;
    std::fs::write(layout.coverage().join("summary.json"), &text)?;
    println!("{text}");
    Ok(())
}

/// Missing integers between the lowest and highest number seen, for the two national series
/// that are numbered without restarting.
fn write_unlisted(layout: &Layout, entries: &[Entry]) -> Result<()> {
    // The ranges leave out misprinted numbers in the listing.
    for (rank, range) in [("ley", 20_000..40_000u32), ("dleg", 1..5_000)] {
        let seen: HashSet<u32> = entries
            .iter()
            .filter(|e| e.rank == rank)
            .filter_map(|e| norm::match_key(rank, &e.number).map(|k| k.1))
            .filter(|n| range.contains(n))
            .collect();
        let (Some(&min), Some(&max)) = (seen.iter().min(), seen.iter().max()) else { continue };
        let mut out = Atomic::create(&layout.coverage().join(format!("unlisted/{rank}.jsonl.zst")))?;
        for n in min..max {
            if !seen.contains(&n) {
                out.push(&Unlisted {
                    id: format!("pe:{rank}:{n}"),
                    rank,
                    basis: "gap in the numbering seen in El Peruano; existence not confirmed",
                })?;
            }
        }
        out.finish()?;
    }
    Ok(())
}
