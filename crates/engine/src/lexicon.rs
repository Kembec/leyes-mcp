//! Names people give to norms, and the legal words behind everyday expressions.

use crate::model::Rank;
use crate::text;
use std::collections::HashMap;
use std::sync::LazyLock;

/// A norm as it may appear in the data: rank and normalised number, the two parts of an id.
pub type NormRef = (Rank, String);

#[derive(Debug, Clone)]
pub struct Alias {
    /// Folded words of the name.
    pub words: Vec<&'static str>,
    /// Best candidate first.
    pub norms: Vec<NormRef>,
    /// Written in capitals in the table: an acronym, which inside a text only counts in capitals.
    pub acronym: bool,
    /// Ends in `*` in the table: the word also has an everyday sense ("IGV"), so it only names the norm next to
    /// an article.
    pub loose: bool,
}

/// Aliases by first word, longest first.
pub static ALIASES: LazyLock<HashMap<&'static str, Vec<Alias>>> = LazyLock::new(|| {
    let mut map: HashMap<&'static str, Vec<Alias>> = HashMap::new();
    for row in rows(include_str!("../../../lexicon/aliases.tsv")) {
        let [name, ids, ..] = row[..] else { continue };
        let (name, loose) = name.strip_suffix('*').map_or((name, false), |name| (name, true));
        let words: Vec<&'static str> = name.split(' ').collect();
        let norms = ids.split(',').filter_map(parse_id).collect();
        let acronym = !name.contains(' ') && name.bytes().all(|b| b.is_ascii_uppercase());
        // The table lives as long as the process, so folding acronyms once and keeping them is fine.
        let words = if acronym {
            vec![&*name.to_ascii_lowercase().leak()]
        } else {
            words
        };
        map.entry(words[0]).or_default().push(Alias {
            words,
            norms,
            acronym,
            loose,
        });
    }
    for list in map.values_mut() {
        list.sort_by_key(|a| std::cmp::Reverse(a.words.len()));
    }
    map
});

/// The sound of every word of a name, and the name.
type Spoken = (Vec<String>, &'static Alias);

/// Names of several words by how their first word sounds, longest first, with the sound of every word.
pub static SPOKEN: LazyLock<HashMap<String, Vec<Spoken>>> = LazyLock::new(|| {
    let mut map: HashMap<String, Vec<Spoken>> = HashMap::new();
    for alias in ALIASES.values().flatten().filter(|a| a.words.len() > 1) {
        let sounds: Vec<String> = alias.words.iter().map(|w| text::sound(w)).collect();
        map.entry(sounds[0].clone()).or_default().push((sounds, alias));
    }
    for list in map.values_mut() {
        list.sort_by_key(|(sounds, a)| std::cmp::Reverse((sounds.len(), a.words.clone())));
    }
    map
});

struct LayRow {
    /// A word ending in `*` matches any word with that beginning.
    pattern: Vec<&'static str>,
    terms: &'static str,
    weight: f32,
}

static LAY: LazyLock<Vec<LayRow>> = LazyLock::new(|| {
    rows(include_str!("../../../lexicon/lay.tsv"))
        .filter_map(|row| {
            let [_, pattern, terms, weight] = row[..] else {
                return None;
            };
            Some(LayRow {
                pattern: pattern.split(' ').collect(),
                terms,
                weight: weight.parse().ok()?,
            })
        })
        .collect()
});

fn rows(table: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    table
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.split('\t').collect())
}

/// Splits `pe:<rank>:<number>`.
pub fn parse_id(id: &str) -> Option<NormRef> {
    let mut parts = id.trim().splitn(3, ':');
    parts.next()?;
    let rank = Rank::from_slug(parts.next()?)?;
    Some((rank, parts.next()?.to_string()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expansion {
    /// Legal expression, with accents; one or more words.
    pub term: &'static str,
    /// Between 0 and 1, relative to a word the person did write.
    pub weight: f32,
}

/// Words of the pattern must appear in order with at most this many others between two of them.
const MAX_SKIP: usize = 2;

/// Legal terms for the everyday expressions found in `query`, heaviest first and without repeats.
pub fn expand(query: &str) -> Vec<Expansion> {
    let tokens = text::words(query);
    let words: Vec<&str> = tokens.iter().map(|t| t.folded.as_str()).collect();
    let mut out: Vec<Expansion> = Vec::new();
    for row in LAY
        .iter()
        .filter(|r| (0..words.len()).any(|i| matches_at(&r.pattern, &words[i..])))
    {
        for term in row.terms.split(", ") {
            match out.iter_mut().find(|e| e.term == term) {
                Some(e) => e.weight = e.weight.max(row.weight),
                None => out.push(Expansion {
                    term,
                    weight: row.weight,
                }),
            }
        }
    }
    out.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    out
}

fn matches_at(pattern: &[&str], words: &[&str]) -> bool {
    let (Some(first), Some(word)) = (pattern.first(), words.first()) else {
        return false;
    };
    if !word_matches(first, word) {
        return false;
    }
    pattern.len() == 1
        || (1..=MAX_SKIP + 1).any(|i| words.get(i..).is_some_and(|w| matches_at(&pattern[1..], w)))
}

fn word_matches(pattern: &str, word: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => word.starts_with(prefix),
        None => pattern == word,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_alias_row_is_well_formed_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for row in rows(include_str!("../../../lexicon/aliases.tsv")) {
            assert_eq!(row.len(), 3, "{row:?}");
            assert!(
                row[1].split(',').all(|id| parse_id(id).is_some()),
                "{row:?}"
            );
            assert!(!row[2].is_empty(), "{row:?}");
            assert_eq!(text::fold(row[0]), row[0].trim_end_matches('*').to_ascii_lowercase(), "{row:?}");
            assert!(
                seen.insert(row[0].to_ascii_lowercase()),
                "repeated: {}",
                row[0]
            );
        }
    }

    #[test]
    fn every_lay_row_is_well_formed() {
        for row in rows(include_str!("../../../lexicon/lay.tsv")) {
            assert_eq!(row.len(), 4, "{row:?}");
            let weight: f32 = row[3].parse().unwrap();
            assert!(weight > 0.0 && weight <= 1.0, "{row:?}");
            assert_eq!(text::fold(row[1]), row[1].replace('*', ""), "{row:?}");
        }
    }

    #[test]
    fn street_words_reach_the_legal_ones() {
        for (query, term) in [
            ("me botaron de la chamba sin motivo", "despido arbitrario"),
            ("el papá no pasa pensión del hijo", "alimentos"),
            ("me quieren sacar de la casa", "desalojo"),
            ("no me pagaron el aguinaldo", "gratificación"),
            ("mi esposo me pega", "violencia familiar"),
            ("me chocaron el carro", "accidente de tránsito"),
        ] {
            assert!(
                expand(query).iter().any(|e| e.term == term),
                "{query}: {:?}",
                expand(query)
            );
        }
        assert_eq!(expand("prescripción adquisitiva"), []);
    }
}
