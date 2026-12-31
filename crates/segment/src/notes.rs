//! Editorial notes such as `(*) Artículo modificado por ...`, the only evidence of status in a text.

use leyes_engine::text::fold;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// The whole article was modified, replaced or added.
    Amended,
    /// The whole article was repealed.
    Repealed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub range: Range<usize>,
    pub effect: Effect,
    /// The note announces the newer text, which follows it.
    pub announces: bool,
}

const LONGEST: usize = 900;

/// Notes about a whole article inside `text[range]`. Notes about a paragraph or a numeral say nothing
/// about the status of the article and are left out.
pub fn article_notes(text: &str, range: Range<usize>) -> Vec<Note> {
    let mut out = Vec::new();
    let mut from = range.start;
    while let Some(at) = text[from..range.end].find("(*").map(|i| from + i) {
        let end = note_end(&text[at..range.end]) + at;
        let words = fold(&text[at..end]);
        let mut head = words.split(' ').skip_while(|w| w.bytes().all(|b| b.is_ascii_digit()));
        if head.next() == Some("articulo") {
            // At most "108 b" may stand between the noun and what happened to it.
            let effect = head.take(4).find_map(|w| match w {
                "derogado" => Some(Effect::Repealed),
                "modificado" | "sustituido" | "incorporado" | "restituido" => Some(Effect::Amended),
                _ => None,
            });
            if let Some(effect) = effect {
                let announces = effect == Effect::Amended && text[at..end].trim_end().ends_with(':');
                out.push(Note { range: at..end, effect, announces });
            }
        }
        from = end.max(at + 2);
    }
    out
}

/// A note ends where a line ends with a full stop or a colon.
fn note_end(text: &str) -> usize {
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        let closed = line.trim_end().ends_with(['.', ':']);
        end += line.len();
        if closed || end > LONGEST {
            break;
        }
    }
    text[..end].trim_end().len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_notes_about_the_whole_article_count() {
        let text = "(*) Numeral derogado por la Ley N° 1.\n(*) Artículo modificado por el artículo 1 de la\nLey N° 28607, publicada el 4 de octubre de 2005.\nOtro.";
        let notes = article_notes(text, 0..text.len());
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].effect, Effect::Amended);
        assert!(text[notes[0].range.clone()].ends_with("2005."));
    }
}
