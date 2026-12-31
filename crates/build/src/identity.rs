//! Canonical ids out of the names the open corpus gives to its files.

use leyes_engine::model::Rank;

/// Codes whose file name carries no number.
const NAMED: &[(&str, Rank, &str, u8)] = &[
    ("DLEG-CIVIL-1984", Rank::Dleg, "295", 1),
    ("DLEG-CIVIL-2-1984", Rank::Dleg, "295", 2),
    ("DLEG-PENAL-1991", Rank::Dleg, "635", 0),
    ("DLEG-PROCESAL-CIVIL-1993", Rank::Dleg, "768", 1),
    ("DLEG-PROCESAL-CIVIL-2-1993", Rank::Dleg, "768", 2),
    ("DLEG-PROCESAL-PENAL-2004", Rank::Dleg, "957", 1),
    ("DLEG-PROCESAL-PENAL-2-2004", Rank::Dleg, "957", 2),
    ("CON-1993", Rank::Const, "1993", 0),
    ("CODIGO-NINOS-ADOLESCENTES-2000", Rank::Ley, "27337", 0),
    ("LEY-PROCESAL-CONSTITUCIONAL-2021", Rank::Ley, "31307", 0),
    ("LEY-EMPRESAS-FINANCIERO-1996", Rank::Ley, "26702", 0),
    ("LEY-REGIMEN-AGRARIO-2020", Rank::Ley, "31110", 0),
    ("LEY-REMYPE-2003", Rank::Ley, "28015", 0),
];

/// Words the corpus adds to a number to say what the decree approves: `DS-133-2013-EF-CODIGO-TRIBUTARIO`.
const CONTENTS: &[&str] = &["tuo", "codigo", "reglamento", "extincion", "docentes", "lopj"];

/// Kinds of document that are not norms.
const NOT_NORMS: &[&str] = &["articulo", "jurisprudencia", "informe", "oficio", "comunicado", "anexo"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub rank: Rank,
    pub number: String,
    pub volume: u8,
}

/// Rank of the contract for a rank of the open corpus, or `None` when the document is not a norm.
pub fn rank(theirs: &str) -> Option<Rank> {
    if NOT_NORMS.contains(&theirs) {
        return None;
    }
    Some(match theirs {
        "constitucion" => Rank::Const,
        "ley" | "ley_de_reforma_constitucional" | "codigo" => Rank::Ley,
        "ley_organica" => Rank::LeyOrg,
        "resolucion_legislativa" => Rank::Rl,
        "decreto_legislativo" => Rank::Dleg,
        "decreto_ley" => Rank::Dley,
        "decreto_de_urgencia" | "decreto_urgencia" => Rank::Du,
        "decreto_supremo" => Rank::Ds,
        "decreto_supremo_extraordinario" => Rank::Dsext,
        "resolucion_suprema" => Rank::Rs,
        "resolucion_ministerial" => Rank::Rm,
        "resolucion_viceministerial" => Rank::Rvm,
        "resolucion_directoral" => Rank::Rd,
        "ordenanza_regional" => Rank::OrdReg,
        "ordenanza" => Rank::OrdMun,
        "expediente" => Rank::Tc,
        other if other.starts_with("acuerdo") => Rank::Acuerdo,
        other if other.starts_with("resolucion") => Rank::Res,
        _ => Rank::Other,
    })
}

/// Canonical id. A regional norm carries its jurisdiction: regions number on their own.
pub fn id(jurisdiction: &str, rank: Rank, number: &str) -> String {
    // An organic law shares the numbering of the laws.
    let slug = if rank == Rank::LeyOrg { Rank::Ley.slug() } else { rank.slug() };
    format!("{jurisdiction}:{slug}:{number}")
}

/// `identifier` is the file name without extension; `theirs` its rank in the open corpus.
pub fn from_file(identifier: &str, theirs: &str) -> Option<Identity> {
    if let Some(&(_, rank, number, volume)) = NAMED.iter().find(|n| n.0 == identifier) {
        return Some(Identity { rank, number: number.into(), volume });
    }
    let rank = rank(theirs)?;
    let lower = identifier.to_lowercase();
    let parts: Vec<&str> = lower.split('-').filter(|p| !p.is_empty()).collect();
    let plain = matches!(rank, Rank::Ley | Rank::LeyOrg | Rank::Dleg | Rank::Dley | Rank::Rl);
    if plain {
        let long = |p: &&&str| all_digits(p) && (p.len() >= 5 || rank == Rank::Dleg || rank == Rank::Dley);
        if let Some(number) = parts.iter().find(long) {
            return Some(Identity { rank, number: number.trim_start_matches('0').into(), volume: 0 });
        }
        if rank != Rank::Rl {
            let number = plain_number(&parts).unwrap_or(lower.clone());
            return Some(Identity { rank, number, volume: 0 });
        }
    }
    let from = parts.iter().position(|p| p.bytes().any(|b| b.is_ascii_digit())).unwrap_or(0);
    let mut kept = parts[from..].to_vec();
    if let Some(at) = kept.iter().position(|p| CONTENTS.contains(p)).filter(|at| *at >= 2) {
        kept.truncate(at);
    }
    // The corpus appends the year of publication when it differs in form from the year of the number.
    if kept.len() >= 3 && is_long_year(kept[kept.len() - 1]) && is_year(kept[1]) {
        kept.pop();
    }
    let mut number = pad(kept[0]);
    for part in &kept[1..] {
        number.push('-');
        number.push_str(part);
    }
    // `resolucion_sbs`: the number alone would not say who issued it.
    if let (Rank::Res, Some(issuer)) = (rank, theirs.strip_prefix("resolucion_")) {
        if !issuer.contains('_') && !number.contains(issuer) {
            number = format!("{number}-{issuer}");
        }
    }
    Some(Identity { rank, number, volume: 0 })
}

/// Old laws have fewer than five digits: `LEY-9024-1940`.
fn plain_number(parts: &[&str]) -> Option<String> {
    let number = parts.get(1).filter(|p| all_digits(p))?.trim_start_matches('0');
    (!number.is_empty()).then(|| number.to_string())
}

fn all_digits(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
}

fn is_long_year(part: &str) -> bool {
    part.len() == 4 && (part.starts_with("19") || part.starts_with("20")) && all_digits(part)
}

fn is_year(part: &str) -> bool {
    is_long_year(part) || (part.len() == 2 && all_digits(part))
}

/// Numbers are compared with at least three digits, as `citation` writes them.
fn pad(head: &str) -> String {
    if !all_digits(head) {
        return head.to_string();
    }
    format!("{:0>3}", head.trim_start_matches('0'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(file: &str, theirs: &str) -> String {
        from_file(file, theirs).unwrap().number
    }

    #[test]
    fn file_names_become_the_numbers_people_cite() {
        assert_eq!(number("LEY-29733-2011", "ley"), "29733");
        assert_eq!(number("LEY-9024-1940", "ley"), "9024");
        assert_eq!(number("LEY-UNIVERSITARIA-30220-ACTUALIZADA-2014", "ley"), "30220");
        assert_eq!(number("DLEG-052-1981", "decreto_legislativo"), "52");
        assert_eq!(number("DS-008-2023-DE", "decreto_supremo"), "008-2023-de");
        assert_eq!(number("DS-90-95-EF-1995", "decreto_supremo"), "090-95-ef");
        assert_eq!(number("DS-133-2013-EF-CODIGO-TRIBUTARIO-2013", "decreto_supremo"), "133-2013-ef");
        assert_eq!(number("DS-122-94-EF-REGLAMENTO-RENTA-CAP6-1994", "decreto_supremo"), "122-94-ef");
        assert_eq!(number("DS-004-2019-JUS-TUO-27444-2019", "decreto_supremo"), "004-2019-jus");
        assert_eq!(number("RM-0032-2021-DM-MC", "resolucion_ministerial"), "032-2021-dm-mc");
        assert_eq!(number("DU-001-2006", "decreto_de_urgencia"), "001-2006");
        assert_eq!(number("DU-048-95-1995", "decreto_de_urgencia"), "048-95");
        assert_eq!(number("RL-004-2025-2026-CR", "resolucion_legislativa"), "004-2025-2026-cr");
        assert_eq!(number("RL-24928-1988", "resolucion_legislativa"), "24928");
    }

    #[test]
    fn a_resolution_keeps_its_issuer() {
        assert_eq!(number("RESOLUCION-SBS-952-2000-2001", "resolucion_sbs"), "952-2000-sbs");
        assert_eq!(number("RESOLUCION-JNE-0002-2026-JNE", "resolucion_jne"), "002-2026-jne");
    }

    #[test]
    fn commentary_is_not_a_norm_and_codes_keep_their_volume() {
        assert_eq!(from_file("ARTICULO-1-CODIGO-CIVIL-2023", "articulo"), None);
        let civil = from_file("DLEG-CIVIL-2-1984", "decreto_legislativo").unwrap();
        assert_eq!((civil.number.as_str(), civil.volume), ("295", 2));
    }

    #[test]
    fn organic_laws_share_the_numbering_and_regions_do_not() {
        assert_eq!(id("pe", Rank::LeyOrg, "27972"), "pe:ley:27972");
        assert_eq!(id("pe-cus", Rank::OrdReg, "001-2013"), "pe-cus:ord_reg:001-2013");
    }
}
