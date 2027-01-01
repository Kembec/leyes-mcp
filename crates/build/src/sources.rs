//! Walks the raw sources and turns every document into a candidate, or into a counted exclusion.

use crate::record::{Candidate, Origin, TextAt};
use crate::split::{split, Part};
use crate::{congress, elperuano, identity, jsonl, legalize};
use anyhow::{Context, Result};
use leyes_engine::model::{format_day, parse_day, Day, Have, Rank, Source, Status, TextQuality, NO_DATE};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Default)]
pub struct Loaded {
    pub candidates: Vec<Candidate>,
    /// Documents left out, by reason.
    pub excluded: BTreeMap<String, u32>,
    /// Ranks counted by an official catalogue.
    pub denominators: Vec<String>,
}

impl Loaded {
    pub fn exclude(&mut self, reason: &str) {
        *self.excluded.entry(reason.to_string()).or_default() += 1;
    }
}

pub fn load(data: &Path, only_elperuano: bool) -> Result<Loaded> {
    let mut out = Loaded::default();
    updated_editions(&data.join("raw/elperuano-updated"), &mut out)?;
    if !only_elperuano {
        open_corpus(&data.join("raw/legalize-pe"), &mut out)?;
        congress::scans(&data.join("raw/congreso"), &mut out)?;
        jsonl::norms(&data.join("norm"), &mut out)?;
        jsonl::coverage(&data.join("coverage"), &mut out)?;
    }
    Ok(out)
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// What an official document with several norms holds. For a law whose ordered text is there and not its own
/// (`only_ordered`), the norms to read instead: the decrees, which the document does not tell apart.
fn gathers(norms: &[(Rank, String)], only_ordered: bool) -> String {
    let named = |(rank, number): &(Rank, String)| format!("{} {}", rank.label(), number.to_uppercase());
    if only_ordered {
        let decrees: Vec<String> = norms.iter().filter(|(_, n)| n.contains('-')).map(named).collect();
        return format!(
            "El documento oficial no trae su texto original sino su texto único ordenado, con {}. Los artículos pueden \
             tener otro número.",
            decrees.join("; ")
        );
    }
    format!("El documento oficial reúne varias normas: {}.", norms.iter().map(named).collect::<Vec<_>>().join("; "))
}

fn updated_editions(root: &Path, out: &mut Loaded) -> Result<()> {
    let catalogue = root.join("catalogue.json");
    let bytes = fs::read(&catalogue).with_context(|| catalogue.display().to_string())?;
    let entries: Vec<elperuano::Entry> = serde_json::from_slice(&bytes)?;
    let retrieved = fs::read_to_string(root.join("retrieved_at"))?;
    let retrieved = parse_day(&retrieved).context("retrieved_at holds no date")?;
    for entry in entries {
        let norms = elperuano::norms(&entry);
        if norms.is_empty() {
            out.exclude("elperuano: not one identifiable norm");
            continue;
        }
        let path = root.join(format!("txt/{}.txt", entry.id_norma));
        let Ok(bytes) = fs::read(&path) else {
            out.exclude("elperuano: text not downloaded");
            continue;
        };
        let raw = String::from_utf8_lossy(&bytes);
        let edition = elperuano::edition(&raw);
        let sha = sha256(&bytes);
        let ordered = elperuano::is_ordered_text(&entry);
        // A title such as «Ley … y su Reglamento» tells of a second norm even if its number was not read.
        let several = norms.len() > 1 || leyes_engine::text::fold(&entry.titulo).contains(" reglamento");
        let parts = match several {
            true => split(&leyes_segment::pages_to_text(&raw), &norms, ordered),
            false => Vec::new(),
        };
        for _ in parts.iter().filter(|p| p.norm.is_none()) {
            out.exclude("elperuano: stretch of a document with several norms, not attributed");
        }
        for (place, (rank, number)) in norms.iter().enumerate() {
            let principal = place == 0;
            let part =
                parts.iter().find(|p: &&Part| p.norm == Some(place)).map(|p| (p.range.start, p.range.end));
            let has_text = part.is_some() || !several;
            let mut notes = Vec::new();
            if norms.len() > 1 {
                // An ordered text prints the decree that approves it, never the law it orders.
                let only_ordered = !has_text && ordered && !number.contains('-');
                notes.push(gathers(&norms, only_ordered));
                if only_ordered {
                    out.exclude("elperuano: law named by its ordered text, without a text of its own");
                } else if !has_text {
                    out.exclude("elperuano: norm whose text could not be separated with certainty");
                    notes.push("Texto sin separar con certeza dentro del documento oficial.".into());
                }
            }
            let dated = has_text && edition != NO_DATE;
            out.candidates.push(Candidate {
                id: identity::id("pe", *rank, number),
                rank: *rank,
                number: number.to_uppercase(),
                title: if principal { entry.titulo.trim().to_string() } else { String::new() },
                issuer: String::new(),
                jurisdiction: "pe".into(),
                published: NO_DATE,
                status: if dated { Status::InForce } else { Status::Unknown },
                status_basis: if dated {
                    format!("Norma actualizada de El Peruano, edición del {}.", format_day(edition))
                } else {
                    String::new()
                },
                have: if has_text { Have::Text } else { Have::Metadata },
                source: Source {
                    name: "elperuano-updated".into(),
                    url: elperuano::url(entry.id_norma),
                    retrieved,
                    sha256: sha.clone(),
                    consolidated: Some(true),
                    updated: edition,
                    quality: if has_text { TextQuality::Native } else { TextQuality::None },
                },
                origin: Origin::Published,
                volume: 0,
                text: if has_text { TextAt::ElPeruano { path: path.clone(), part } } else { TextAt::None },
                notes,
            });
        }
    }
    Ok(())
}

fn open_corpus(root: &Path, out: &mut Loaded) -> Result<()> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(root).with_context(|| root.display().to_string())? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_dir() && (name == "pe" || name.starts_with("pe-")) {
            markdown(&entry.path(), &mut paths)?;
        }
    }
    paths.sort();
    let retrieved = modified(&root.join("README.md"))?;
    let read: Vec<Result<Candidate, String>> = paths
        .par_iter()
        .map(|path| {
            let file = fs::read(path).map_err(|_| "unreadable file")?;
            let text = std::str::from_utf8(&file).map_err(|_| "not UTF-8")?;
            Ok(legalize::read(path, text, sha256(&file), retrieved)?)
        })
        .collect();
    for candidate in read {
        match candidate {
            Ok(candidate) => out.candidates.push(candidate),
            Err(reason) => out.exclude(&format!("legalize-pe: {reason}")),
        }
    }
    Ok(())
}

fn markdown(directory: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            markdown(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path);
        }
    }
    Ok(())
}

/// The corpus is a downloaded copy: its files carry the day of the download.
fn modified(path: &Path) -> Result<Day> {
    let seconds = fs::metadata(path)?.modified()?.duration_since(UNIX_EPOCH)?.as_secs();
    Ok(Day::try_from(seconds / 86_400)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_law_with_only_its_ordered_text_names_the_decrees_to_read() {
        let norms = [(Rank::Ds, "006-2026-jus".to_string()), (Rank::Ley, "27444".to_string())];
        assert_eq!(
            gathers(&norms, true),
            "El documento oficial no trae su texto original sino su texto único ordenado, con Decreto Supremo \
             006-2026-JUS. Los artículos pueden tener otro número."
        );
        assert_eq!(
            gathers(&norms, false),
            "El documento oficial reúne varias normas: Decreto Supremo 006-2026-JUS; Ley 27444."
        );
    }
}
