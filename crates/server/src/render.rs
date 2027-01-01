//! Compact text for a model to read. The law is copied as it comes; only the facts around it are worded here.

use std::fmt::Write;

use leyes_engine::answer::{CoverageAnswer, NormBrief, NormInfo, NotServed, ReadAnswer, SearchAnswer, TraceAnswer};

fn standing(status: &str) -> &str {
    match status {
        "in_force" => "vigente",
        "repealed" => "derogada",
        _ => "vigencia no confirmada",
    }
}

fn facts(n: &NormInfo) -> String {
    let mut out = format!("{} | {}", n.title, standing(n.status));
    if let Some(basis) = &n.status_basis {
        let _ = write!(out, " (según {basis})");
    }
    let _ = write!(out, " | publicada: {}", n.published.as_deref().unwrap_or("fecha desconocida"));
    if n.consolidated == Some(true) {
        out.push_str(" | texto consolidado");
    }
    let _ = write!(out, " | {}", n.source_url);
    for warning in &n.warnings {
        let _ = write!(out, "\nAviso: {warning}");
    }
    out
}

fn brief(n: &NormBrief) -> String {
    let date = n.published.as_deref().unwrap_or("sin fecha");
    format!("{} ({date}), {} [{}]", n.name, n.title, n.id)
}

fn briefs(norms: &[NormBrief]) -> String {
    norms.iter().map(|n| format!("\n- {}", brief(n))).collect()
}

fn unserved(items: &[NotServed]) -> String {
    let mut out = String::new();
    for item in items {
        let line = match item {
            NotServed::TooMany { read } => format!("Citaste más de lo que cabe en una respuesta: van {read}; pide el resto aparte."),
            NotServed::NotUnderstood { citation } => format!("No reconozco una cita en «{citation}»."),
            NotServed::NormNotNamed { citation } => format!("«{citation}»: falta decir de qué norma."),
            NotServed::Ambiguous { citation, candidates } => {
                format!("«{citation}» puede ser cualquiera de estas; repite con su id:{}", briefs(candidates))
            }
            NotServed::TextNotHeld { citation, norm, notes } => {
                let notes: String = notes.iter().map(|n| format!("\n{n}")).collect();
                format!("«{citation}»: existe, pero no tengo su texto. {} {}{notes}", brief(norm), norm.source_url)
            }
            NotServed::NotHeld { citation, names } => {
                format!("«{citation}»: no la tengo ({}). Eso no dice si existe.", names.join("; "))
            }
            NotServed::NoSuchArticle { citation, article, norm, articles, also_in } => {
                let mut line = format!("«{citation}»: {} no tiene {article}. Tiene: {}.", norm.name, articles.join(", "));
                if !also_in.is_empty() {
                    let _ = write!(line, " Ese número sí está en:{}", briefs(also_in));
                }
                line
            }
        };
        out.push_str(&line);
        out.push_str("\n\n");
    }
    out
}

fn cut(out: &mut String, day: &str) {
    let _ = write!(out, "Corte de los datos: {day}");
}

pub fn search(a: &SearchAnswer) -> String {
    let mut out = unserved(&a.unserved);
    if a.results.is_empty() {
        out.push_str("Sin resultados.\n\n");
    }
    for (i, f) in a.results.iter().enumerate() {
        let _ = writeln!(out, "{}. {}{}", i + 1, f.citation, if f.cited { " (citado)" } else { "" });
        if !f.context.is_empty() {
            let _ = writeln!(out, "{}", f.context);
        }
        let _ = writeln!(out, "{}", facts(&f.norm));
        let before = if f.offset > 0 { "[…] " } else { "" };
        let after = if f.offset + f.snippet.len() < f.length { " […]" } else { "" };
        let _ = writeln!(out, "{before}{}{after}\n", f.snippet);
    }
    cut(&mut out, &a.cut);
    out
}

pub fn read(a: &ReadAnswer) -> String {
    let mut out = unserved(&a.unserved);
    for r in &a.readings {
        let _ = writeln!(out, "{}: {}", r.norm.name, facts(&r.norm));
        for note in &r.notes {
            let _ = writeln!(out, "Nota: {note}");
        }
        if let Some(part) = &r.part {
            let _ = writeln!(out, "Pediste {part}: va el artículo entero.");
        }
        if !r.changed_by.is_empty() {
            let _ = writeln!(out, "Normas que la cambian:{}", briefs(&r.changed_by));
        }
        for p in &r.passages {
            let _ = writeln!(out, "\n[{}{}{}]\n{}", p.citation, if p.context.is_empty() { "" } else { " | " }, p.context, p.text);
        }
        if let Some(next) = r.next_offset {
            let _ = writeln!(out, "\nSigue: offset {next} de {}.", r.length);
        }
        out.push('\n');
    }
    cut(&mut out, &a.cut);
    out
}

pub fn trace(a: &TraceAnswer) -> String {
    let mut out = unserved(&a.unserved);
    if let Some(t) = &a.trace {
        let _ = writeln!(out, "{}: {}", t.norm.name, facts(&t.norm));
        let _ = writeln!(out, "Relaciones: {} de {}.", t.links.len(), t.total);
        for l in &t.links {
            let way = if l.direction == "received" { "de" } else { "a" };
            let article = l.article.as_deref().map(|x| format!(", {x}")).unwrap_or_default();
            let _ = writeln!(out, "\n{} {way} {}{article}\n{}: «{}»", l.relation, brief(&l.other), l.stated_in, l.evidence);
        }
        out.push('\n');
    }
    cut(&mut out, &a.cut);
    out
}

pub fn coverage(a: &CoverageAnswer) -> String {
    let mut out = format!("{} normas, {} artículos y partes.\n", a.norms, a.units);
    for l in &a.lines {
        let share = l.percent.map_or("sin catálogo oficial para comparar".into(), |p| format!("{p:.1} % del catálogo oficial"));
        let _ = writeln!(
            out,
            "{} ({}): {} con texto, {} solo ficha, {} faltan; {share}",
            l.label, l.years, l.text, l.metadata, l.missing
        );
    }
    let _ = writeln!(out, "Origen: {}", a.corpus.join("; "));
    cut(&mut out, &a.cut);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_norm_without_text_says_which_document_gathers_it() {
        let norm = NormBrief {
            id: "pe:ley:27444".into(),
            name: "Ley 27444".into(),
            title: "Ley del Procedimiento Administrativo General".into(),
            published: None,
            status: "unknown",
            source_url: "https://example.org/12".into(),
        };
        let notes = vec!["El documento oficial reúne varias normas: Ley 27444.".to_string()];
        let said = unserved(&[NotServed::TextNotHeld { citation: "ley 27444 art 10".into(), norm, notes }]);
        assert!(said.contains("no tengo su texto"));
        assert!(said.ends_with("https://example.org/12\nEl documento oficial reúne varias normas: Ley 27444.\n\n"));
    }
}
