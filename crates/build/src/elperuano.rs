//! Reader of the official updated editions of El Peruano: catalogue entry to the norms it names.

use leyes_engine::citation;
use leyes_engine::lexicon::NormRef;
use leyes_engine::model::{day_from_ymd, Day, Rank, NO_DATE};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Entry {
    pub id_norma: u32,
    pub titulo: String,
    #[serde(default)]
    pub nro_norma: String,
}

/// A reader's guide and a compendium of unrelated norms.
const NOT_ONE_NORM: &[u32] = &[120_046, 100_012];

/// Entries whose number is missing, incomplete or misprinted in the catalogue.
const FIXED: &[(u32, Rank, &str)] = &[
    (1, Rank::Const, "1993"),
    (12, Rank::Ds, "006-2026-jus"),
    (35, Rank::Ds, "003-97-tr"),
    (100_009, Rank::Ley, "26702"),
    (120_007, Rank::Rm, "010-93-jus"),
    (120_035, Rank::Ley, "27626"),
    (120_036, Rank::Ley, "29785"),
    (120_039, Rank::Ds, "003-2021-jus"),
    (120_042, Rank::Ley, "31053"),
    (120_045, Rank::Rl, "004-2025-2026-cr"),
];

/// A number that is not the principal one and that the title of its own entry contradicts: entry, printed, meant.
const MISPRINTED: &[(u32, &str, &str)] = &[(14, "27587", "27584")];

pub fn url(id: u32) -> String {
    format!("https://diariooficial.elperuano.pe/Normas/obtenerDocumento?idNorma={id}")
}

/// Norms the document holds, the principal one first. Empty when it is not a norm or names none.
pub fn norms(entry: &Entry) -> Vec<NormRef> {
    if NOT_ONE_NORM.contains(&entry.id_norma) {
        return Vec::new();
    }
    let mut out: Vec<NormRef> = Vec::new();
    for cite in citation::parse(&entry.nro_norma) {
        if let Some(best) = cite.norms.into_iter().next().filter(|n| !out.contains(n)) {
            out.push(best);
        }
    }
    for (_, printed, meant) in MISPRINTED.iter().filter(|m| m.0 == entry.id_norma) {
        out.iter_mut().filter(|n| n.1 == *printed).for_each(|n| n.1 = (*meant).to_string());
    }
    if is_ordered_text(entry) {
        // The ordered text belongs to the decree that approved it, not to the law it orders.
        if let Some(decree) = out.iter().position(|n| n.0 == Rank::Ds) {
            out[..=decree].rotate_right(1);
        }
    }
    if let Some(&(_, rank, number)) = FIXED.iter().find(|f| f.0 == entry.id_norma) {
        let principal = (rank, number.to_string());
        out.retain(|n| *n != principal);
        out.insert(0, principal);
    }
    out
}

/// A "texto único ordenado": the document prints the decree that approves it and the ordered text.
pub fn is_ordered_text(entry: &Entry) -> bool {
    let title = leyes_engine::text::fold(&entry.titulo);
    title.starts_with("texto unico ordenado") || title.starts_with("tuo ")
}

/// Date printed on the cover (`11/12/2024`): up to when the edition is current.
pub fn edition(text: &str) -> Day {
    let dates = text.lines().take(12).filter_map(|line| {
        let mut parts = line.trim().split('/').map(|p| p.parse::<u32>().ok());
        let (d, m, y) = (parts.next()??, parts.next()??, parts.next()??);
        let valid = (1..=31).contains(&d) && (1..=12).contains(&m) && (1990..2100).contains(&y);
        valid.then(|| day_from_ymd(y as i32, m, d))
    });
    dates.max().unwrap_or(NO_DATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id_norma: u32, titulo: &str, nro_norma: &str) -> Entry {
        Entry { id_norma, titulo: titulo.into(), nro_norma: nro_norma.into() }
    }

    #[test]
    fn the_law_comes_before_its_regulation() {
        let found = norms(&entry(23, "LEY DE PROTECCIÓN", "LEY Nº 29733\r\nDECRETO SUPREMO Nº 016-2024-JUS"));
        assert_eq!(found[0], (Rank::Ley, "29733".into()));
        assert_eq!(found[1], (Rank::Ds, "016-2024-jus".into()));
    }

    #[test]
    fn a_misprinted_number_is_corrected_and_a_guide_is_no_norm() {
        assert_eq!(norms(&entry(100_009, "LEY GENERAL", "LEY N° 26102"))[0].1, "26702");
        let ordered = entry(14, "TEXTO ÚNICO ORDENADO DE LA LEY 27584", "DECRETO SUPREMO Nº 011-2019-JUS  LEY 27587");
        assert_eq!(norms(&ordered), [(Rank::Ds, "011-2019-jus".into()), (Rank::Ley, "27584".into())]);
        assert!(norms(&entry(120_046, "GUÍA DEL LECTOR", "Guía 00")).is_empty());
    }

    #[test]
    fn the_cover_date_is_read() {
        assert_eq!(edition("ACTUALIZADA\n11/12/2024\n"), day_from_ymd(2024, 12, 11));
        assert_eq!(edition("sin fecha"), NO_DATE);
    }
}
