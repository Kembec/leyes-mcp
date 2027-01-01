//! Reader of the open corpus (`legalize-pe`): front matter to facts, and body to clean text.

use crate::entities;
use crate::identity;
use crate::record::{Candidate, Origin, TextAt};
use leyes_engine::model::{parse_day, Day, Have, Source, Status, TextQuality, NO_DATE};
use serde::Deserialize;
use std::path::Path;

/// Date the corpus puts on texts it summarised instead of copying.
const SUMMARISED: &str = "2024-01-01";
/// Where ministries upload their PDFs.
const UPLOADS: &str = "www.gob.pe/uploads/document/file/";
/// Files whose text is another norm's, and that norm. An article of it cited under the file's number would
/// be a false quotation, as single ordered texts number their articles anew.
const WRONG_TEXT: &[(&str, &str)] = &[
    ("DL-25593-1992", "Decreto Supremo 010-2003-TR"),
    ("DLEG-1149-2012", "Decreto Supremo 006-2024-IN"),
    ("DLEG-1192-2015", "Decreto Supremo 015-2020-VIVIENDA"),
    ("DLEG-650-1991", "Decreto Supremo 001-97-TR"),
    ("DLEG-776-1993", "Decreto Supremo 156-2004-EF"),
    ("DLEG-854-1996", "Decreto Supremo 007-2002-TR"),
    ("LEY-27444-2001", "Decreto Supremo 004-2019-JUS"),
    ("LEY-27584-2001", "Decreto Supremo 011-2019-JUS"),
    ("LEY-29985-2000", "Ley 27309"),
];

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
    let url = front.source.unwrap_or_default();
    // The corpus guesses the date of what it read from a PDF: laws of 1998 appear as of 2026, and of 2024 as of 1992.
    let published = match url.split_once("epdoc2.elperuano.pe/EpPo/DescargaIN.asp?Referencias=") {
        Some((_, reference)) => date_in(reference).unwrap_or(NO_DATE),
        None if url.contains(UPLOADS) => NO_DATE,
        None => day(&front.publication_date),
    };
    if numbered_by_upload(&url, &who.number) {
        return Err("number taken from the address of the file, not from the norm");
    }
    let third_party = url.contains("lpderecho.pe");
    // The gazette's page around the norm, with its columns out of order: cutting by headings loses articles.
    let whole_page = url.contains("epdoc2.elperuano.pe");
    let mut notes = Vec::new();
    let summarised = front.last_updated.as_deref() == Some(SUMMARISED) && day(&front.publication_date) != day(&front.last_updated);
    let wrong = WRONG_TEXT.iter().find(|(file, _)| *file == front.identifier).map(|(_, held)| held);
    let without_text = summarised || wrong.is_some();
    if url.contains("spij.minjus.gob.pe") && !without_text {
        notes.push("Texto de SPIJ recogido por legalize-pe, con corte a junio de 2026.".to_string());
    }
    if third_party && !without_text {
        notes.push("Copia no oficial, tomada de lpderecho.pe.".to_string());
    }
    if whole_page && !without_text {
        notes.push("Tomado de la página completa del diario: puede traer artículos de normas vecinas. Confírmalo en el enlace.".to_string());
    }
    if summarised {
        notes.push("La fuente solo tiene un resumen; aquí no se muestra como texto de la norma.".to_string());
    }
    if let Some(held) = wrong {
        notes.push(format!("La fuente guarda bajo este número el texto de otra norma: {held}. Aquí no se muestra como propio."));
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
        origin: match (whole_page, third_party) {
            (true, _) => Origin::Page,
            (false, true) => Origin::Copy,
            (false, false) => Origin::Published,
        },
        volume: who.volume,
        text: if without_text {
            TextAt::None
        } else {
            TextAt::Legalize { path: path.to_path_buf(), third_party }
        },
        notes,
    })
}

/// Publication date in the link to a page of the gazette: base64 of `2326731_320240919`, code and date.
fn date_in(reference: &str) -> Option<Day> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut decoded = String::new();
    let (mut bits, mut held) = (0u32, 0);
    for byte in reference.trim_end_matches('=').bytes() {
        bits = (bits << 6 | ALPHABET.iter().position(|b| *b == byte)? as u32) & 0xFFFF;
        held += 6;
        if held >= 8 {
            held -= 8;
            decoded.push(char::from((bits >> held) as u8));
        }
    }
    let date = decoded.len().checked_sub(8).and_then(|at| decoded.get(at..))?;
    parse_day(&format!("{}-{}-{}", date.get(..4)?, date.get(4..6)?, date.get(6..)?))
}

/// Some files are numbered after the upload they came from: `…/file/4393991/30908-LEY.pdf` as Law 43939. The corpus
/// holds those norms under their own number too.
fn numbered_by_upload(url: &str, number: &str) -> bool {
    url.split_once(UPLOADS).is_some_and(|(_, upload)| {
        let id = upload.split('/').next().unwrap_or_default();
        number.len() >= 5 && id.starts_with(number)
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
    fn a_text_kept_under_the_number_of_another_norm_is_not_served_as_its_own() {
        for (id, rank, held) in [("LEY-27584-2001", "ley", "011-2019-JUS"), ("DLEG-854-1996", "decreto_legislativo", "007-2002-TR")] {
            let c = read(Path::new("x.md"), &file(id, rank, "2026-04-05"), String::new(), 0).unwrap();
            assert!(matches!((&c.text, c.have), (TextAt::None, Have::Metadata)), "{id}");
            assert!(c.notes.len() == 1 && c.notes[0].contains(held), "{id}: {:?}", c.notes);
        }
    }

    #[test]
    fn a_number_taken_from_the_address_of_the_file_is_refused() {
        let from = |id: &str| {
            let text = file(id, "ley", "2026-04-05");
            let url = "cdn.www.gob.pe/uploads/document/file/4393991/30908-LEY.pdf";
            read(Path::new("x.md"), &text.replace("spij.minjus.gob.pe/x", url), String::new(), 0)
        };
        assert!(from("LEY-43939-2019").is_err());
        assert!(from("LEY-30908-2019").is_ok());
    }

    #[test]
    fn the_date_comes_from_the_link_and_a_guessed_one_is_dropped() {
        let from = |url: &str| {
            let text = file("LEY-32120-1992", "ley", "2026-04-07").replace("spij.minjus.gob.pe/x", url);
            read(Path::new("x.md"), &text, String::new(), 0).unwrap().published
        };
        let page = "epdoc2.elperuano.pe/EpPo/DescargaIN.asp?Referencias=";
        assert_eq!(Some(from(&format!("{page}MjMyNjczMV8zMjAyNDA5MTk="))), parse_day("2024-09-19"));
        assert_eq!(from(&format!("{page}MjMy*")), NO_DATE);
        assert_eq!(from("cdn.www.gob.pe/uploads/document/file/356826/x.pdf"), NO_DATE);
    }

    #[test]
    fn a_whole_page_of_the_gazette_is_the_last_resort_and_says_so() {
        let text = file("LEY-32267-2025", "ley", "2026-04-07").replace("spij.minjus.gob.pe", "epdoc2.elperuano.pe");
        let c = read(Path::new("x.md"), &text, String::new(), 0).unwrap();
        assert!(c.origin == Origin::Page && c.notes.iter().any(|n| n.contains("normas vecinas")));
    }

    #[test]
    fn lines_added_by_a_publisher_are_dropped() {
        let text = "---\na: 1\n---\nEl acreedor.\n*Ver jurisprudencia aquí.*\n";
        assert_eq!(body(text, true), "El acreedor.\n");
    }
}
