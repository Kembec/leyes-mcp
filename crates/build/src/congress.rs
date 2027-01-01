//! Reader of the scanned laws of the Congress archive, already turned into text page by page.
//!
//! Laws, decree-laws and legislative resolutions share one numbering there, so the text says which it is.

use crate::identity;
use crate::record::{Candidate, Origin, TextAt};
use crate::sources::Loaded;
use anyhow::{Context, Result};
use leyes_engine::model::{day_from_ymd, format_day, parse_day, Day, Have, Rank, Source, Status, TextQuality, NO_DATE};
use leyes_engine::text::fold;
use serde::Deserialize;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Deserialize)]
struct Scan {
    folder: String,
    number: u32,
    url: String,
    sha256: String,
    retrieved_at: String,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    text: String,
    #[serde(default)]
    confidence: f32,
    #[serde(default)]
    native: bool,
}

/// Mean confidence of the reader under which a page is noise more than text.
const READABLE: f32 = 0.6;
const SHORTEST: usize = 120;
/// How much of the start of the text names the norm.
const HEADER: usize = 600;

pub fn scans(root: &Path, out: &mut Loaded) -> Result<()> {
    for folder in ["Leyes", "DecretosLegislativos"] {
        let path = root.join(format!("{folder}.jsonl"));
        let Ok(file) = File::open(&path) else { continue };
        for line in BufReader::new(file).lines() {
            let line = line.with_context(|| path.display().to_string())?;
            // The archive is still being read: its last line may be half written.
            let Ok(scan) = serde_json::from_str::<Scan>(&line) else {
                out.exclude("congress: unreadable line");
                continue;
            };
            match candidate(scan) {
                Ok(candidate) => out.candidates.push(candidate),
                Err(reason) => out.exclude(&format!("congress: {reason}")),
            }
        }
    }
    Ok(())
}

fn candidate(scan: Scan) -> Result<Candidate, &'static str> {
    let native = scan.pages.iter().all(|p| p.native);
    let confidence = scan.pages.iter().map(|p| p.confidence).sum::<f32>() / scan.pages.len().max(1) as f32;
    let text = scan.pages.iter().map(|p| p.text.trim()).collect::<Vec<_>>().join("\n");
    let rank = rank(&scan.folder, &text);
    let number = scan.number.to_string();
    let readable = text.len() >= SHORTEST && (native || confidence >= READABLE);
    let mut notes = Vec::new();
    let promulgated = promulgated(&text);
    if readable && promulgated != NO_DATE {
        notes.push(format!("Promulgada el {}, según el texto.", format_day(promulgated)));
    }
    Ok(Candidate {
        id: identity::id("pe", rank, &number),
        rank,
        number,
        title: String::new(),
        issuer: String::new(),
        jurisdiction: "pe".into(),
        published: NO_DATE,
        status: Status::Unknown,
        status_basis: String::new(),
        have: if readable { Have::Text } else { Have::Metadata },
        source: Source {
            name: "congreso".into(),
            url: scan.url,
            retrieved: parse_day(&scan.retrieved_at).ok_or("no retrieval date")?,
            sha256: scan.sha256,
            consolidated: Some(false),
            updated: NO_DATE,
            quality: match (readable, native) {
                (false, _) => TextQuality::None,
                (true, true) => TextQuality::Native,
                (true, false) => TextQuality::Ocr,
            },
        },
        origin: Origin::Published,
        volume: 0,
        text: if readable {
            TextAt::Packed(zstd::encode_all(text.as_bytes(), 3).map_err(|_| "text not packed")?)
        } else {
            TextAt::None
        },
        notes,
    })
}

fn rank(folder: &str, text: &str) -> Rank {
    if folder == "DecretosLegislativos" {
        return Rank::Dleg;
    }
    let header = fold(&text[..text.floor_char_boundary(HEADER)]);
    let first = [("decreto ley n", Rank::Dley), ("resolucion legislativa n", Rank::Rl), ("ley n", Rank::Ley)]
        .into_iter()
        .filter_map(|(name, rank)| header.find(name).map(|at| (at, rank)))
        .min_by_key(|(at, _)| *at);
    first.map_or(Rank::Ley, |(_, rank)| rank)
}

const MONTHS: [&str; 12] = [
    "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre",
    "noviembre", "diciembre",
];

/// "a los siete días del mes de noviembre de mil novecientos cuarenta y cuatro": the last one signs the
/// promulgation; the ones before it are of the approval.
fn promulgated(text: &str) -> Day {
    let folded = fold(text);
    let words: Vec<&str> = folded.split(' ').collect();
    let mut dates = (0..words.len()).filter(|&i| words[i] == "dias" || words[i] == "dia").filter_map(|i| {
        let tail = &words[i + 1..(i + 16).min(words.len())];
        let at = tail.iter().take(4).position(|w| MONTHS.contains(w) || *w == "setiembre")?;
        let month = MONTHS.iter().position(|m| *m == tail[at]).unwrap_or(8) as u32 + 1;
        let day = (1..=4).rev().find_map(|n| amount(words.get(i.checked_sub(n)?..i)?))?;
        let from = at + 1 + tail[at + 1..].iter().take_while(|w| ["de", "del", "ano"].contains(w)).count();
        let year = (1..=6).rev().find_map(|n| amount(tail.get(from..from + n)?))?;
        let valid = (1..=31).contains(&day) && (1900..=2100).contains(&year);
        valid.then(|| day_from_ymd(year as i32, month, day))
    });
    dates.next_back().unwrap_or(NO_DATE)
}

/// A number in words, or in figures; `None` if any word is not part of one.
fn amount(words: &[&str]) -> Option<u32> {
    if let [figures] = words {
        if let Ok(n) = figures.parse() {
            return Some(n);
        }
    }
    let mut total = 0;
    for (i, word) in words.iter().enumerate() {
        total += match *word {
            "y" if i > 0 && i + 1 < words.len() => 0,
            "mil" => {
                let thousands = total.max(1);
                total = 0;
                thousands * 1000
            }
            other => value(other)?,
        };
    }
    (total > 0).then_some(total)
}

fn value(word: &str) -> Option<u32> {
    Some(match word {
        "un" | "uno" | "primero" | "primer" => 1,
        "dos" => 2,
        "tres" => 3,
        "cuatro" => 4,
        "cinco" => 5,
        "seis" => 6,
        "siete" => 7,
        "ocho" => 8,
        "nueve" => 9,
        "diez" => 10,
        "once" => 11,
        "doce" => 12,
        "trece" => 13,
        "catorce" => 14,
        "quince" => 15,
        "dieciseis" => 16,
        "diecisiete" => 17,
        "dieciocho" => 18,
        "diecinueve" => 19,
        "veinte" => 20,
        "veintiun" | "veintiuno" => 21,
        "veintidos" => 22,
        "veintitres" => 23,
        "veinticuatro" => 24,
        "veinticinco" => 25,
        "veintiseis" => 26,
        "veintisiete" => 27,
        "veintiocho" => 28,
        "veintinueve" => 29,
        "treinta" => 30,
        "treintiun" | "treintiuno" => 31,
        "cuarenta" => 40,
        "cincuenta" => 50,
        "sesenta" => 60,
        "setenta" => 70,
        "ochenta" => 80,
        "noventa" => 90,
        "novecientos" => 900,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_says_which_kind_of_norm_a_number_is() {
        assert_eq!(rank("Leyes", "Régimen de Pensiones\nDECRETO LEY N° 20530\nEL PRESIDENTE"), Rank::Dley);
        assert_eq!(rank("Leyes", "LEY N° 10,000\nCrédito\nsuplementario"), Rank::Ley);
        assert_eq!(rank("Leyes", "RESOLUCION LEGISLATIVA N° 13282\nse aprueba"), Rank::Rl);
        assert_eq!(rank("DecretosLegislativos", "Ley N° 25280"), Rank::Dleg);
    }

    #[test]
    fn the_last_signature_dates_the_promulgation() {
        let text = "Casa del Congreso, en Lima, a los treinta y un días del mes de octubre de mil novecientos \
                    cuarenta y cuatro. Dado en Lima, a los siete días del mes de noviem-\nbre de mil novecientos \
                    cuarenta y cuatro. MANUEL PRADO.";
        assert_eq!(promulgated(text), day_from_ymd(1944, 11, 7));
        assert_eq!(promulgated("a los 15 días del mes de junio de 1986."), day_from_ymd(1986, 6, 15));
        assert_eq!(promulgated("un año, tres dos mil días de plazo"), NO_DATE);
        assert_eq!(promulgated("a los tres días del mes de julio del año dos mil once"), day_from_ymd(2011, 7, 3));
    }
}
