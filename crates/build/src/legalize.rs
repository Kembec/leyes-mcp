//! Reader of the open corpus (`legalize-pe`): front matter to facts, and body to clean text.

use crate::entities;
use crate::identity;
use crate::record::{Candidate, TextAt};
use leyes_engine::model::{parse_day, Day, Have, Source, Status, TextQuality, NO_DATE};
use serde::Deserialize;
use std::path::Path;

/// Date the corpus puts on texts it summarised instead of copying.
const SUMMARISED: &str = "2024-01-01";
/// Its text is the 2019 single ordered text, with other article numbers.
const WRONG_TEXT: &str = "LEY-27444-2001";

#[derive(Debug, Deserialize)]
struct Front {
    title: String,
    identifier: String,
    rank: Option<String>,
    publication_date: Option<String>,
    last_updated: Option<String>,
    source: Option<String>,
    jurisdiction: Option<String>,
    issuing_entity: Option<String>,
}

/// Front matter and body of a file.
pub fn split(file: &str) -> Option<(&str, &str)> {
    file.strip_prefix("---\n")?.split_once("\n---\n")
}

/// `Err` carries the reason why the file is left out.
pub fn read(path: &Path, file: &str, sha256: String, retrieved: Day) -> Result<Candidate, &'static str> {
    let (front, _) = split(file).ok_or("no front matter")?;
    let front: Front = serde_yaml_ng::from_str(front).map_err(|_| "unreadable front matter")?;
    let theirs = front.rank.as_deref().unwrap_or_default();
    let who = identity::from_file(&front.identifier, theirs).ok_or("not a norm")?;
    let jurisdiction = front.jurisdiction.unwrap_or_else(|| "pe".into());
    let day = |d: &Option<String>| d.as_deref().and_then(parse_day).unwrap_or(NO_DATE);
    let published = day(&front.publication_date);
    let url = front.source.unwrap_or_default();
    let third_party = url.contains("lpderecho.pe");
    let mut notes = Vec::new();
    let summarised = front.last_updated.as_deref() == Some(SUMMARISED) && published != day(&front.last_updated);
    let wrong = front.identifier == WRONG_TEXT;
    let without_text = summarised || wrong;
    if url.contains("spij.minjus.gob.pe") && !without_text {
        notes.push("Texto de SPIJ recogido por legalize-pe, con corte a junio de 2026.".to_string());
    }
    if third_party {
        notes.push("Copia no oficial, tomada de lpderecho.pe.".to_string());
    }
    if summarised {
        notes.push("La fuente solo tiene un resumen; aquí no se muestra como texto de la norma.".to_string());
    }
    if wrong {
        notes.push("La fuente guarda bajo este número el TUO de 2019, no el texto de la ley.".to_string());
    }
    Ok(Candidate {
        id: identity::id(&jurisdiction, who.rank, &who.number),
        rank: who.rank,
        number: who.number.to_uppercase(),
        title: entities::decode(&front.title).into_owned(),
        issuer: front.issuing_entity.unwrap_or_default(),
        jurisdiction,
        published,
        // The corpus says `in_force` in every file, so its status proves nothing.
        status: Status::Unknown,
        status_basis: String::new(),
        have: if without_text { Have::Metadata } else { Have::Text },
        source: Source {
            name: "legalize-pe".into(),
            url,
            retrieved,
            sha256,
            consolidated: None,
            updated: NO_DATE,
            quality: if without_text { TextQuality::None } else { TextQuality::Native },
        },
        unofficial: third_party,
        volume: who.volume,
        text: if without_text {
            TextAt::None
        } else {
            TextAt::Legalize { path: path.to_path_buf(), third_party }
        },
        notes,
    })
}

/// Lines a publisher adds around the norm. Whole lines are dropped; no line of the norm is changed.
pub fn body(file: &str, third_party: bool) -> String {
    const ADDED: &[&str] = &["ver jurisprudencia", "revise tambien", "lea tambien", "para ubicar de manera rapida", "inicio "];
    let text = split(file).map_or(file, |(_, body)| body);
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        if line.starts_with("[(Enlace Web:") {
            continue;
        }
        if third_party {
            let folded = leyes_engine::text::fold(line);
            if ADDED.iter().any(|a| folded.starts_with(a)) || folded.contains("por lp pasion por el derecho") {
                continue;
            }
        }
        out.push_str(&entities::decode(line));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: &str, rank: &str, updated: &str) -> String {
        format!("---\ntitle: T\nidentifier: {id}\nrank: {rank}\npublication_date: '1996-12-09'\nlast_updated: '{updated}'\nstatus: in_force\nsource: >-\n  https://spij.minjus.gob.pe/x\n---\nArtículo 1.- Uno.\n")
    }

    #[test]
    fn a_folded_source_is_read_and_the_status_is_not_believed() {
        let text = file("LEY-26887-1997", "ley", "1997-12-09");
        let c = read(Path::new("x.md"), &text, String::new(), 0).unwrap();
        assert_eq!((c.id.as_str(), c.status), ("pe:ley:26887", Status::Unknown));
        assert_eq!(c.source.url, "https://spij.minjus.gob.pe/x");
    }

    #[test]
    fn a_summary_keeps_no_text_and_commentary_is_left_out() {
        let c = read(Path::new("x.md"), &file("LEY-26702-1996", "ley", SUMMARISED), String::new(), 0).unwrap();
        assert!(matches!(c.text, TextAt::None));
        assert!(read(Path::new("x.md"), &file("ARTICULO-1", "articulo", "2023-01-01"), String::new(), 0).is_err());
    }

    #[test]
    fn lines_added_by_a_publisher_are_dropped() {
        let text = "---\na: 1\n---\nEl acreedor.\n*Ver jurisprudencia aquí.*\n";
        assert_eq!(body(text, true), "El acreedor.\n");
    }
}
