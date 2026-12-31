//! Prints, per file, how complete the segmentation is: `leyes-segment <file>...`
//! `.html` is cleaned as HTML, `.txt` as pages of a PDF, anything else is read as it is.

use leyes_engine::model::{LabelKind, Status, UnitKind};
use leyes_segment::{html_to_text, pages_to_text, segment};
use std::collections::BTreeMap;

fn main() -> std::io::Result<()> {
    println!("file\tarticles\thighest\tapproving\tprovisions\tannex\tsuperseded\trepealed\tgaps\tduplicates");
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path)?;
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        if bytes.starts_with(b"%PDF") {
            println!("{name}\tPDF: extract its text first");
            continue;
        }
        let raw = String::from_utf8_lossy(&bytes);
        let text = match path.rsplit('.').next() {
            Some("html") => html_to_text(&raw),
            Some("txt") => pages_to_text(&raw),
            _ => raw.into_owned(),
        };
        let units = segment(&text);
        let of = |kind| units.iter().filter(move |u| u.kind == kind);
        let mut numbers: BTreeMap<u16, u32> = BTreeMap::new();
        let mut labels = BTreeMap::new();
        for unit in units.iter().filter(|u| !u.superseded) {
            if unit.kind == UnitKind::Article && unit.label.kind() == LabelKind::Arabic {
                *numbers.entry(unit.label.number()).or_default() += 1;
            }
            if matches!(unit.kind, UnitKind::Article | UnitKind::Provision) {
                *labels.entry(unit.label).or_insert(0) += 1;
            }
        }
        let highest = numbers.keys().last().copied().unwrap_or(0);
        let gaps: Vec<String> =
            (1..=highest).filter(|n| !numbers.contains_key(n)).map(|n| n.to_string()).collect();
        let twice: Vec<String> = labels.iter().filter(|l| *l.1 > 1).map(|l| l.0.short()).collect();
        println!(
            "{name}\t{}\t{highest}\t{}\t{}\t{}\t{}\t{}\t{}:{}\t{}:{}",
            numbers.len(),
            of(UnitKind::ApprovingArticle).count(),
            of(UnitKind::Provision).count(),
            of(UnitKind::Annex).count(),
            units.iter().filter(|u| u.superseded).count(),
            units.iter().filter(|u| u.status == Status::Repealed && !u.superseded).count(),
            gaps.len(),
            gaps.iter().take(12).cloned().collect::<Vec<_>>().join(","),
            twice.len(),
            twice.iter().take(8).cloned().collect::<Vec<_>>().join(","),
        );
    }
    Ok(())
}
