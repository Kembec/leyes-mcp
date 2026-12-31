//! Turns what the sources deliver into the plain text that is stored and segmented.

use std::collections::HashMap;

const BLOCKS: &[&str] = &[
    "p", "div", "br", "tr", "li", "ul", "ol", "table", "h1", "h2", "h3", "h4", "h5", "h6", "section",
    "article", "blockquote", "hr",
];

/// Visible text of an HTML document: one line per block, table cells separated by ` | `.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        push_text(&mut out, &rest[..open]);
        rest = &rest[open..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |end| &rest[end + 3..]);
            continue;
        }
        let Some(close) = rest.find('>') else { break };
        let tag = &rest[1..close];
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        rest = &rest[close + 1..];
        if ["script", "style", "head"].contains(&name.as_str()) && !tag.starts_with('/') {
            let end = format!("</{name}");
            let lower = rest.to_ascii_lowercase();
            rest = lower.find(&end).map_or("", |at| &rest[at..]);
        } else if BLOCKS.contains(&name.as_str()) {
            break_line(&mut out);
        } else if (name == "td" || name == "th") && tag.starts_with('/') {
            out.push_str(" | ");
        }
    }
    push_text(&mut out, rest);
    out.lines().map(|l| l.trim().trim_end_matches('|').trim_end()).collect::<Vec<_>>().join("\n")
}

fn break_line(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn push_text(out: &mut String, raw: &str) {
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        let mut used = c.len_utf8();
        let mut c = c;
        if c == '&' {
            if let Some((decoded, len)) = entity(rest) {
                (c, used) = (decoded, len);
            }
        }
        if c.is_whitespace() {
            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
        rest = &rest[used..];
    }
}

fn entity(text: &str) -> Option<(char, usize)> {
    let end = text.bytes().take(12).position(|b| b == b';')?;
    let name = &text[1..end];
    let c = if let Some(hex) = name.strip_prefix("#x").or(name.strip_prefix("#X")) {
        char::from_u32(u32::from_str_radix(hex, 16).ok()?)?
    } else if let Some(decimal) = name.strip_prefix('#') {
        char::from_u32(decimal.parse().ok()?)?
    } else {
        match name {
            "nbsp" => ' ', "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'',
            "aacute" => 'á', "eacute" => 'é', "iacute" => 'í', "oacute" => 'ó', "uacute" => 'ú',
            "Aacute" => 'Á', "Eacute" => 'É', "Iacute" => 'Í', "Oacute" => 'Ó', "Uacute" => 'Ú',
            "ntilde" => 'ñ', "Ntilde" => 'Ñ', "uuml" => 'ü', "Uuml" => 'Ü', "deg" => '°',
            "ordm" => 'º', "ordf" => 'ª', "ldquo" => '“', "rdquo" => '”', "lsquo" => '‘',
            "rsquo" => '’', "laquo" => '«', "raquo" => '»', "ndash" => '–', "mdash" => '—',
            "hellip" => '…', "bull" => '•', "middot" => '·', "iquest" => '¿', "iexcl" => '¡',
            _ => return None,
        }
    };
    Some((c, end + 1))
}

/// Drops the furniture of text extracted from a PDF whose pages are separated by form feeds: running
/// titles and page numbers. No line of the norm is changed.
pub fn pages_to_text(pages: &str) -> String {
    const EDGE: usize = 6;
    let pages: Vec<Vec<&str>> = pages.split('\u{c}').map(|p| p.lines().collect()).collect();
    let at_edge = |i: usize, len: usize| i < EDGE || i + EDGE >= len;
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for page in &pages {
        let mut edge: Vec<&str> =
            page.iter().enumerate().filter(|(i, _)| at_edge(*i, page.len())).map(|(_, l)| l.trim()).collect();
        edge.sort_unstable();
        edge.dedup();
        for line in edge {
            *seen.entry(line).or_default() += 1;
        }
    }
    let often = (pages.len() / 5).max(4);
    let mut out = String::new();
    for page in &pages {
        for (i, line) in page.iter().enumerate() {
            let text = line.trim();
            let running = text.contains("NORMAS LEGALES ACTUALIZADAS")
                || at_edge(i, page.len())
                    && (seen.get(text).is_some_and(|&n| n >= often)
                        || !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit() || b == b' '));
            if !running {
                out.push_str(line.trim_end());
                out.push('\n');
            }
        }
    }
    out
}
