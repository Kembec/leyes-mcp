//! Norm text from the page HTML. Only the clean article markup is accepted: the older
//! page-layout conversion carries neighbouring norms and lost its accented characters.
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, PartialEq)]
pub enum Extracted {
    Text(String),
    /// No usable text, with the reason.
    Unusable(&'static str),
}

const BLOCKS: [&str; 14] =
    ["p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "li", "tr", "br", "table", "ul", "ol"];

pub fn extract(html: &str) -> Extracted {
    if html.trim().is_empty() {
        return Extracted::Unusable("no_html");
    }
    if html.contains('\u{fffd}') {
        return Extracted::Unusable("broken_encoding");
    }
    if html.contains("position:absolute") && !html.contains("class=\"story\"") {
        return Extracted::Unusable("page_layout");
    }
    let body = html.find("<body").map_or(html, |i| &html[i..]);
    let text = plain(body);
    if text.len() < 40 {
        return Extracted::Unusable("empty");
    }
    Extracted::Text(text)
}

/// Markup to lines: block elements break lines, table cells are separated by ` | `.
fn plain(markup: &str) -> String {
    let mut out = String::with_capacity(markup.len() / 2);
    let mut rest = markup;
    let mut skipping: Option<&str> = None;
    while let Some(open) = rest.find('<') {
        if skipping.is_none() {
            push_text(&mut out, &rest[..open]);
        }
        rest = &rest[open..];
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|i| i + 3)
        } else {
            rest.find('>').map(|i| i + 1)
        };
        let Some(end) = end else { break };
        let tag = &rest[..end];
        rest = &rest[end..];
        let closing = tag.starts_with("</");
        let name: String = tag
            .trim_start_matches(['<', '/'])
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        if let Some(until) = skipping {
            if closing && name == until {
                skipping = None;
            }
        } else if name == "style" || name == "script" {
            skipping = Some(if name == "style" { "style" } else { "script" });
        } else if BLOCKS.contains(&name.as_str()) {
            out.push('\n');
        } else if (name == "td" || name == "th") && closing {
            out.push_str(" | ");
        }
    }
    if skipping.is_none() {
        push_text(&mut out, rest);
    }
    tidy(&out)
}

/// Source line breaks inside a text run are plain spaces.
fn push_text(out: &mut String, raw: &str) {
    let decoded = html_escape::decode_html_entities(raw);
    out.extend(decoded.chars().map(|c| if c.is_whitespace() { ' ' } else { c }));
}

fn tidy(text: &str) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let joined = words.join(" ");
        let joined = joined.trim_matches(|c| c == '|' || c == ' ');
        if !joined.is_empty() {
            lines.push(joined.to_string());
        }
    }
    lines.join("\n").nfc().collect()
}

/// Letters and digits only, for checking a stored text against the page independently of layout.
pub fn skeleton(text: &str) -> String {
    text.nfc().filter(|c| c.is_alphanumeric()).collect()
}

/// Every text node of the body with tags removed by a different route than `extract`.
pub fn page_skeleton(html: &str) -> String {
    let body = html.find("<body").map_or(html, |i| &html[i..]);
    let visible: String = body
        .split('<')
        .map(|part| part.split_once('>').map_or(part, |(_, text)| text))
        .collect();
    skeleton(&html_escape::decode_html_entities(&visible))
}
