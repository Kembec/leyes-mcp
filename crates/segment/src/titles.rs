//! Some codes print the title of an article on the line above its number. Read top to bottom, that
//! line looks like the end of the article before it; here it goes back to the one it names.

use crate::scan::Found;
use leyes_engine::model::LabelKind;
use std::ops::Range;

/// A norm prints its titles above when at least this share of its articles end that way. Below it, a
/// short last line is a signature, a table cell or a list item.
const SHARE: usize = 40;
const FEWEST: usize = 5;
const LONGEST: usize = 160;
const WRAPPED_LINES: usize = 3;

pub fn move_titles_down(text: &str, found: &mut [Found]) {
    let mut pairs = 0;
    let mut titles: Vec<(usize, Range<usize>)> = Vec::new();
    for i in 1..found.len() {
        let (before, next) = (&found[i - 1], &found[i]);
        if next.label.kind() != LabelKind::Arabic || before.run != next.run || before.repealed {
            continue;
        }
        pairs += 1;
        if let Some(title) = last_line_title(text, before.range.clone()) {
            titles.push((i, title));
        }
    }
    if titles.len() < FEWEST || titles.len() * 100 < pairs * SHARE {
        return;
    }
    for (i, title) in titles {
        let before = &mut found[i - 1].range;
        before.end = before.start + text[before.start..title.start].trim_end().len();
        found[i].range.start = title.start;
        found[i].heading = Some(title);
    }
}

/// The closing lines of a unit when they read as a title: after a finished sentence, starting with a
/// capital and with no full stop.
fn last_line_title(text: &str, unit: Range<usize>) -> Option<Range<usize>> {
    let body = &text[unit.clone()];
    if body.ends_with(['.', ',', ';', ':', ')', '”', '"', '»', '-']) {
        return None;
    }
    let mut start = body.len();
    for _ in 0..WRAPPED_LINES {
        let above = body[..start].trim_end();
        start = above.rfind('\n')? + 1;
        let line = body[start..].trim_start();
        if line.len() > LONGEST {
            return None;
        }
        if line.starts_with(char::is_uppercase) {
            let sentence = body[..start].trim_end();
            let finished = sentence.ends_with(['.', ')', '”', '"', '»']) && sentence.contains(char::is_whitespace);
            return finished.then(|| unit.start + start..unit.end);
        }
        if !line.starts_with(char::is_lowercase) {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::segment;

    fn code(articles: usize) -> String {
        (1..=articles)
            .map(|n| format!("Título del asunto\nnúmero {n}\nArtículo {n}.- El plazo es de {n} días\nhábiles.\n"))
            .collect()
    }

    #[test]
    fn a_title_printed_above_belongs_to_the_article_it_names() {
        let text = code(8);
        let units = segment(&text);
        let third = units.iter().find(|u| u.label.number() == 3 && u.label.suffix().is_none()).expect("article 3");
        assert_eq!(&text[third.range.clone()], "Título del asunto\nnúmero 3\nArtículo 3.- El plazo es de 3 días\nhábiles.");
        assert_eq!(third.heading.clone().map(|h| &text[h]), Some("Título del asunto\nnúmero 3"));
    }

    #[test]
    fn a_single_short_last_line_stays_where_it_was() {
        let mut text: String = (1..=8).map(|n| format!("Artículo {n}.- El plazo es de {n} días.\n")).collect();
        text = text.replace("de 4 días.\n", "de 4 días.\nTabla anexa\n");
        let units = segment(&text);
        let fourth = units.iter().find(|u| u.label.number() == 4).expect("article 4");
        assert!(text[fourth.range.clone()].ends_with("Tabla anexa"));
    }
}
