//! Rank, number, identifier and jurisdiction of a norm as printed by the source.
use unicode_normalization::UnicodeNormalization;

/// Upper case without accents.
pub fn fold(text: &str) -> String {
    text.nfd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect::<String>()
        .to_uppercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub const LAW_RANKS: [&str; 5] = ["ley", "rl", "dleg", "dley", "du"];

pub fn rank(kind: &str, issuer: &str) -> &'static str {
    let kind = fold(kind);
    let issuer = fold(issuer);
    let k = kind.as_str();
    match k {
        "LEY" => "ley",
        "LEY ORGANICA" => "ley_org",
        "DECRETO LEGISLATIVO" => "dleg",
        "DECRETO LEY" | "DECRETOS LEYES" => "dley",
        "DECRETO DE URGENCIA" => "du",
        "DECRETO SUPREMO EXTRAORDINARIO" => "dsext",
        "DECRETO SUPREMO" => "ds",
        "RESOLUCION SUPREMA" => "rs",
        "RESOLUCION MINISTERIAL" => "rm",
        "RESOLUCION VICE MINISTERIAL" | "RESOLUCION VICEMINISTERIAL" => "rvm",
        "RESOLUCION DIRECTORAL" => "rd",
        "ORDENANZA REGIONAL" => "ord_reg",
        "ORDENANZA MUNICIPAL" => "ord_mun",
        "ORDENANZA" if issuer.contains("REGIONAL") => "ord_reg",
        "ORDENANZA" => "ord_mun",
        _ if k.starts_with("RESOLUCION LEGISLATIVA") => "rl",
        _ if k.starts_with("RESOLUCION") => "res",
        _ if k.starts_with("ACUERDO") => "acuerdo",
        _ => "other",
    }
}

/// `N° 003-2013-JUS` to `003-2013-jus`.
pub fn number(printed: &str) -> String {
    let lower = printed.trim().to_lowercase();
    let start = lower.find(|c: char| c.is_ascii_digit()).unwrap_or(lower.len());
    // Only the "number" marker is dropped; any other leading letters are part of the number.
    let marker: String = lower[..start].chars().filter(|c| c.is_alphabetic()).collect();
    let is_marker = matches!(marker.as_str(), "" | "n" | "no" | "nº" | "nª" | "º" | "ª");
    let body = if is_marker { &lower[start..] } else { &lower[..] };
    body.split_whitespace()
        .collect::<String>()
        .trim_matches(|c| c == '.' || c == '-')
        .to_string()
}

pub fn base_id(rank: &str, number: &str, op: &str) -> String {
    if number.is_empty() {
        format!("pe:{rank}:op-{op}")
    } else {
        format!("pe:{rank}:{number}")
    }
}

/// Key used to match the same law-rank norm across sources: digits of the number, plus the
/// year for urgency decrees, which restart every year.
pub fn match_key(rank: &str, number: &str) -> Option<(String, u32, u32)> {
    let mut groups = number.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
    let first: u32 = groups.next()?.parse().ok()?;
    let rank = if rank == "ley_org" { "ley" } else { rank };
    let year = if rank == "du" { groups.find(|g| g.len() == 4)?.parse().ok()? } else { 0 };
    Some((rank.to_string(), first, year))
}

const REGIONS: [(&str, &str); 26] = [
    ("AMAZONAS", "pe-ama"), ("ANCASH", "pe-anc"), ("APURIMAC", "pe-apu"), ("AREQUIPA", "pe-are"),
    ("AYACUCHO", "pe-aya"), ("CAJAMARCA", "pe-caj"), ("CALLAO", "pe-cal"), ("CUSCO", "pe-cus"),
    ("HUANCAVELICA", "pe-huv"), ("HUANUCO", "pe-huc"), ("ICA", "pe-ica"), ("JUNIN", "pe-jun"),
    ("LA LIBERTAD", "pe-lal"), ("LAMBAYEQUE", "pe-lam"), ("LORETO", "pe-lor"),
    ("MADRE DE DIOS", "pe-mdd"), ("MOQUEGUA", "pe-moq"), ("PASCO", "pe-pas"), ("PIURA", "pe-piu"),
    ("PUNO", "pe-pun"), ("SAN MARTIN", "pe-sam"), ("TACNA", "pe-tac"), ("TUMBES", "pe-tum"),
    ("UCAYALI", "pe-uca"), ("LIMA", "pe-lim"), ("CUZCO", "pe-cus"),
];

/// Regional ordinances take the region of the issuer; everything else stays national (`pe`),
/// including municipal ones, whose region the source does not state.
pub fn jurisdiction(rank: &str, issuer: &str) -> &'static str {
    if rank != "ord_reg" {
        return "pe";
    }
    let padded = format!(" {} ", fold(issuer));
    REGIONS
        .iter()
        .find(|(name, _)| padded.contains(&format!(" {name} ")))
        .map_or("pe", |(_, code)| code)
}
