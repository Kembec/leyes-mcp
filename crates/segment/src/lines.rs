//! Recognises what a single line opens: an article, a provision, a division, an annex.

use leyes_engine::model::{parse_roman, Label};
use leyes_engine::text::fold;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opening {
    /// `rest` is the offset, inside the line, of what follows the label.
    Article { label: Label, quoted: bool, rest: usize },
    Provision { number: u16, quoted: bool, rest: usize },
    /// Heading of a group of provisions; indexes `PROVISION_GROUPS`.
    Group(usize),
    Division { level: usize, rest: usize },
    Annex,
    /// `(*) Artículos 70 al 75.- Derogados por ...`
    RepealedRange { first: u16, last: u16 },
}

const MARK: &str = r#"^[\s#*_>]*(?P<q>[“"«]?)[\s*_]*"#;

fn re(body: &str) -> Regex {
    Regex::new(&format!("{MARK}{body}")).expect("constant pattern")
}

static ARTICLE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?:Art[ií]culo|ART[IÍ]CULO|Art\.|ART\.)[\s*_]*(?:N[°º]\s*)?(?P<n>\d{1,4}|[IVXL]+\b|[A-Za-zÁÉÍÓÚáéíóú]+)(?P<o>\s?[°ºª])?(?:\s?[-–]\s?(?P<s>[A-Z])\b|\s(?P<s2>[A-Z])\s?[.\-–])?[°º]?")
});
static DIVISION: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?P<d>LIBRO|Libro|SECCI[OÓ]N|Secci[oó]n|T[IÍ]TULO|T[ií]tulo|SUB[ -]?CAP[IÍ]TULO|Subcap[ií]tulo|CAP[IÍ]TULO|Cap[ií]tulo)\s+(?P<n>[IVXLC]+(?:\s?-\s?[A-Z])?\b|\d{1,2}\b|[A-Za-zÁÉÍÓÚáéíóú]+)")
});
static GROUP: LazyLock<Regex> = LazyLock::new(|| re(r"(?:DISPOSICI[OÓ]N(?:ES)?|Disposici[oó]n(?:es)?)\b"));
static ANNEX: LazyLock<Regex> = LazyLock::new(|| re(r"ANEXOS?(?:\s+(?:N[°º]\s*)?(?:\d+|[IVX]+|[A-Z])\b)?[\s.:*_-]*$"));
static RANGE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"\(\*+\)\s*Art[ií]culos?\s+(\d{1,4})[°º]?\s+(?:al?|y)\s+(\d{1,4})[°º]?\s*[.\-–:]*\s*(?i:derogad)")
});

fn starts_lower(text: &str) -> bool {
    text.trim_start_matches([' ', '*', '_', '\t']).starts_with(char::is_lowercase)
}

/// 1 for "primera" or "primero", 21 for "vigésimo primera"; 0 for "única". Returns words used.
fn ordinal(words: &[String]) -> Option<(u16, usize)> {
    const UNITS: &[&str] =
        &["primer", "segund", "tercer", "cuart", "quint", "sext", "septim", "octav", "noven"];
    const TENS: &[(&str, u16)] =
        &[("decim", 10), ("vigesim", 20), ("trigesim", 30), ("cuadragesim", 40), ("quincuagesim", 50)];
    let bare = |w: &str| w.strip_suffix(['a', 'o']).unwrap_or(w).to_string();
    let unit = |w: &str| UNITS.iter().position(|u| *u == bare(w)).map(|i| i as u16 + 1);
    let first = words.first()?;
    match bare(first).as_str() {
        "unic" => return Some((0, 1)),
        "setim" => return Some((7, 1)),
        "undecim" => return Some((11, 1)),
        "duodecim" => return Some((12, 1)),
        _ => {}
    }
    if let Some(n) = unit(first) {
        return Some((n, 1));
    }
    for (stem, ten) in TENS {
        let Some(tail) = first.strip_prefix(stem) else { continue };
        let tail = tail.strip_prefix(['a', 'o']).unwrap_or(tail);
        if tail.is_empty() {
            let next = words.get(1).and_then(|w| if w.starts_with("setim") { Some(7) } else { unit(w) });
            return Some(next.map_or((*ten, 1), |n| (ten + n, 2)));
        }
        return unit(tail).or((tail.starts_with("setim")).then_some(7)).map(|n| (ten + n, 1));
    }
    None
}

fn article(line: &str) -> Option<Opening> {
    let c = ARTICLE.captures(line)?;
    let number = &c["n"];
    let suffix = c.name("s").or(c.name("s2")).and_then(|s| s.as_str().chars().next());
    let label = if let Ok(n) = number.parse::<u16>() {
        Label::arabic(n, suffix)
    } else if let Some(n) = parse_roman(number).filter(|_| number.chars().all(char::is_uppercase)) {
        Label::roman(n)
    } else {
        // "Artículo único" is article 1: the engine's label has no separate form for it.
        Label::arabic(ordinal(&[fold(number)])?.0.max(1), None)
    };
    let mut rest = c.get(0)?.end();
    let after = &line[rest..];
    // "Artículo 5 de la Ley" and "Artículo 5, inciso" at the start of a wrapped line are references.
    if starts_lower(after) || after.trim_start().starts_with([',', ';', ')']) {
        return None;
    }
    rest += after.len() - after.trim_start_matches([' ', '.', '-', '–', '—', ':', '°', 'º', '*', '_']).len();
    if starts_lower(&line[rest..]) && !after.contains(['-', '–']) {
        return None;
    }
    Some(Opening::Article { label, quoted: !c["q"].is_empty(), rest })
}

fn provision(line: &str) -> Option<Opening> {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| re(r"(?P<w>[A-ZÁÉÍÓÚ][A-Za-zÁÉÍÓÚáéíóú]+(?: [A-Za-zÁÉÍÓÚáéíóú]+)?)"));
    let c = HEAD.captures(line)?;
    let name = c.name("w")?;
    let words: Vec<String> = name.as_str().split(' ').map(fold).collect();
    let (number, used) = ordinal(&words)?;
    let end = name.start() + name.as_str().split(' ').take(used).map(|w| w.len() + 1).sum::<usize>() - 1;
    let after = &line[end..];
    let sep = after.trim_start_matches([' ', '*', '_']);
    if !(sep.is_empty() || sep.starts_with(['.', '-', '–', '—', ':']) || fold(sep).starts_with("disposicion")) {
        return None;
    }
    let rest = line.len() - after.trim_start_matches([' ', '.', '-', '–', '—', ':', '*', '_']).len();
    Some(Opening::Provision { number, quoted: !c["q"].is_empty(), rest })
}

fn group(line: &str) -> Option<Opening> {
    let c = GROUP.captures(line)?;
    let words = fold(line);
    if line.len() > 110 || starts_lower(&line[c.get(0)?.end()..]) && !line.contains("omplementaria") {
        return None;
    }
    let order = [("final", 2), ("transitori", 3), ("modificatori", 4), ("derogatori", 5)];
    let first = words.split(' ').find_map(|w| order.iter().find(|(p, _)| w.starts_with(p)).map(|o| o.1));
    let fallback = if words.contains("complementaria") { Some(1) } else { None };
    first.or(fallback).map(Opening::Group)
}

fn division(line: &str) -> Option<Opening> {
    let c = DIVISION.captures(line)?;
    let kind = fold(&c["d"]);
    let level = ["libro", "seccion", "titulo", "capitulo"].iter().position(|k| *k == kind).unwrap_or(4);
    let number = &c["n"];
    let named = number.starts_with(|ch: char| ch.is_ascii_digit())
        || number.starts_with(['I', 'V', 'X', 'L', 'C']) && number.chars().all(|ch| !ch.is_lowercase())
        || fold(number) == "preliminar"
        || ordinal(&[fold(number)]).is_some();
    let rest = c.get(0)?.end();
    let after = &line[rest..];
    if !named || line.len() > 160 || starts_lower(after) || after.starts_with([',', ';', ')']) {
        return None;
    }
    Some(Opening::Division { level, rest })
}

/// What `line` opens. `in_provisions` allows a bare ordinal ("Primera.-") to open a provision.
pub fn opening(line: &str, in_provisions: bool) -> Option<Opening> {
    if let Some(c) = RANGE.captures(line) {
        let (first, last) = (c[2].parse().ok()?, c[3].parse().ok()?);
        return (first < last && last - first < 200).then_some(Opening::RepealedRange { first, last });
    }
    article(line)
        .or_else(|| group(line))
        .or_else(|| division(line))
        .or_else(|| ANNEX.is_match(line).then_some(Opening::Annex))
        .or_else(|| if in_provisions { provision(line) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(line: &str) -> Option<Label> {
        match opening(line, false) {
            Some(Opening::Article { label, .. }) => Some(label),
            _ => None,
        }
    }

    #[test]
    fn article_headers_in_every_shape() {
        for (line, want) in [
            ("Artículo 1.- La defensa de la persona", Label::arabic(1, None)),
            ("Artículo 108-B. Feminicidio", Label::arabic(108, Some('B'))),
            ("ARTÍCULO ÚNICO.- Objeto", Label::arabic(1, None)),
            ("Art. 5° Definiciones", Label::arabic(5, None)),
            ("Artículo primero.- Aprobar", Label::arabic(1, None)),
            ("**Artículo 1°.-** Promúlgase", Label::arabic(1, None)),
            ("“Artículo II.- La ley no ampara", Label::roman(2)),
        ] {
            assert_eq!(label(line), Some(want), "{line}");
        }
    }

    #[test]
    fn wrapped_references_are_not_headers() {
        for line in ["Artículo 5 de la Ley", "artículo 6.", "Artículo 2, inciso 4", "Artículos 1132 a 1350;"] {
            assert_eq!(label(line), None, "{line}");
        }
    }

    #[test]
    fn provisions_and_ranges() {
        let number = |line| match opening(line, true) {
            Some(Opening::Provision { number, .. }) => Some(number),
            _ => None,
        };
        assert_eq!(number("ÚNICA. Derogación"), Some(0));
        assert_eq!(number("Vigésimo Primera.- Plazo"), Some(21));
        assert_eq!(number("Decimotercera. Plazo"), Some(13));
        assert_eq!(number("Primera instancia"), None);
        assert_eq!(
            opening("(*) Artículos 70 al 75.- Derogados por la séptima", false),
            Some(Opening::RepealedRange { first: 70, last: 75 })
        );
    }
}
