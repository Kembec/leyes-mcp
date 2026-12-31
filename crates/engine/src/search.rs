//! From a question to ranked articles: what it cites goes first, then what its words find.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::ops::Range;

use crate::answer::{Found, NotServed, SearchAnswer};
use crate::authority;
use crate::container::DataError;
use crate::engine::{cite_of, cites, describe, first_distinct, Engine};
use crate::layout::idf;
use crate::model::{Label, Unit};
use crate::postings::{top_k, Hit};
use crate::query::{terms, without_cites, Filters, QueryTerm};
use crate::text;

/// Candidates read in full to be ordered again.
const REREAD: usize = 50;
/// The same for each of the other wordings, which only have to bring what the question missed.
const REREAD_OTHER: usize = 30;
const PER_NORM: usize = 3;
/// Words inside which terms count as being together.
const WINDOW: usize = 40;
const SNIPPET: usize = 420;
/// Terms with the lowest weight are dropped past this many, to bound the time of a long question.
const MAX_TERMS: usize = 32;
/// Other wordings read besides the question itself.
pub const MOST_WORDINGS: usize = 4;
/// How slowly a position loses value when several rankings are joined.
const RANK_DAMPING: f32 = 10.0;

/// A term with its rarity already in the weight.
struct Weighted {
    term: String,
    weight: f32,
    written: bool,
}

struct Ranked {
    number: u32,
    unit: Unit,
    text: String,
    score: f32,
    /// Byte where the densest part of the text starts.
    focus: usize,
}

impl Engine {
    pub fn search(&self, query: &str, filters: &Filters, k: usize) -> Result<SearchAnswer, DataError> {
        self.search_said(query, &[], filters, k)
    }

    /// `also` are other wordings of the same question: an article several of them find goes first.
    pub fn search_said(
        &self,
        query: &str,
        also: &[&str],
        filters: &Filters,
        k: usize,
    ) -> Result<SearchAnswer, DataError> {
        let mut answer = SearchAnswer { results: Vec::new(), unserved: Vec::new(), cut: self.meta.cut.clone() };
        let k = k.clamp(1, REREAD);
        let mut only = None;
        if let Some(written) = &filters.norm {
            let cites = cites(written);
            match self.resolve(&cites.into_iter().next().unwrap_or_default(), written)? {
                Ok((norm, _)) => only = Some(norm),
                Err(reason) => {
                    answer.unserved.push(reason);
                    return Ok(answer);
                }
            }
        }
        let cites = cites(query);
        let rest = terms(&without_cites(query, &cites));
        let (cites, more) = first_distinct(cites);
        let mut taken: Vec<u32> = Vec::new();
        let mut left_out = more;
        for cite in &cites {
            if taken.len() >= k {
                left_out = true;
                break;
            }
            let written = query.get(cite.start..cite.end).unwrap_or(query);
            if cite.norms.is_empty() && only.is_none() {
                continue;
            }
            let norm = match only.filter(|_| cite.norms.is_empty()) {
                Some(norm) => norm,
                None => match self.resolve(cite, written)? {
                    Ok((norm, _)) => norm,
                    Err(_) if only.is_some() => continue,
                    Err(reason) => {
                        let known = match &reason {
                            NotServed::TextNotHeld { norm, .. } => self.tables.norm_number(&norm.id),
                            _ => None,
                        };
                        answer.unserved.push(reason);
                        if let Some(number) = known.map(|n| self.in_its_place(n, &rest)).transpose()?.flatten() {
                            if !taken.contains(&number) {
                                taken.push(number);
                                answer.results.push(self.exact(number, &rest, false)?);
                            }
                        }
                        continue;
                    }
                },
            };
            // The person asked to stay inside one norm.
            if only.is_some_and(|o| o != norm) {
                continue;
            }
            let mut units = Vec::new();
            for label in &cite.articles {
                units.extend(self.tables.units_cited(norm, *label)?.first());
            }
            if cite.articles.is_empty() && rest.is_empty() {
                units.extend(self.tables.units_of(norm)?.next());
            } else if cite.articles.is_empty() {
                // The norm was named and the rest of the question says what to look for inside it.
                let inside = self.rank(&rest, &Filters::default(), Some(norm), REREAD_OTHER)?;
                units.extend(inside.iter().take(PER_NORM).map(|r| r.number));
            } else if units.len() < cite.articles.len() {
                answer.unserved.push(self.no_such_article(norm, cite, written)?);
            }
            // Whoever cites a norm that was replaced also needs the one that rules now.
            let place = if only.is_none() { self.in_its_place(norm, &rest)? } else { None };
            units.extend(place);
            for number in units {
                if taken.contains(&number) {
                    continue;
                }
                // What its words found inside the norm is a choice, not a citation left unread.
                left_out |= taken.len() >= k && !cite.articles.is_empty();
                if taken.len() < k {
                    taken.push(number);
                    answer.results.push(self.exact(number, &rest, Some(number) != place)?);
                }
            }
        }
        if left_out {
            answer.unserved.push(NotServed::TooMany { read: taken.len() });
        }
        // A question that is only a citation has its answer: what its words find elsewhere is noise.
        if !cites.is_empty() && rest.is_empty() && (only.is_none() || !answer.results.is_empty()) {
            return Ok(answer);
        }
        let mut per_norm: HashMap<u32, usize> = HashMap::new();
        for ranked in self.rank_said(query, also, filters, only)? {
            if answer.results.len() >= k {
                break;
            }
            let count = per_norm.entry(ranked.unit.norm).or_default();
            if taken.contains(&ranked.number) || (only.is_none() && *count >= PER_NORM) {
                continue;
            }
            *count += 1;
            answer.results.push(self.found(ranked, false)?);
        }
        Ok(answer)
    }

    /// What answers `rest` in the norm that replaced `norm`, or how that norm opens.
    fn in_its_place(&self, norm: u32, rest: &[QueryTerm]) -> Result<Option<u32>, DataError> {
        let Some(successor) = self.successor(norm)? else { return Ok(None) };
        let opening = self.tables.units_of(successor)?.next();
        if rest.is_empty() {
            return Ok(opening);
        }
        let inside = self.rank(rest, &Filters::default(), Some(successor), REREAD_OTHER)?;
        Ok(inside.first().map(|r| r.number).or(opening))
    }

    /// A result reached by its number and not by its words.
    fn exact(&self, number: u32, rest: &[QueryTerm], cited: bool) -> Result<Found, DataError> {
        let unit = self.tables.unit(number)?;
        let text = self.tables.text(unit.at, unit.len)?;
        let focus = self.weigh(rest)?.map_or(0, |w| density(&text, &w).1);
        self.found(Ranked { number, unit, text, score: 1.0, focus }, cited)
    }

    /// Terms that exist in the index, weighted by rarity; `None` when there are none.
    fn weigh(&self, terms: &[QueryTerm]) -> Result<Option<Vec<Weighted>>, DataError> {
        let mut out = Vec::with_capacity(terms.len());
        for t in terms {
            if let Some(cursor) = self.postings.cursor(&t.term)? {
                let weight = t.weight * idf(self.tables.unit_count(), cursor.count());
                out.push(Weighted { term: t.term.clone(), weight, written: t.written });
            }
        }
        out.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        out.truncate(MAX_TERMS);
        Ok((!out.is_empty()).then_some(out))
    }

    /// Each wording ranked on its own and joined by position, because scores of two questions do not
    /// compare. All weigh the same: the words of the person are no better guess than those of the law.
    fn rank_said(
        &self,
        query: &str,
        also: &[&str],
        filters: &Filters,
        only: Option<u32>,
    ) -> Result<Vec<Ranked>, DataError> {
        let first = self.rank(&terms(query), filters, only, REREAD)?;
        if also.is_empty() {
            return Ok(first);
        }
        let mut lists = vec![first];
        for said in also.iter().take(MOST_WORDINGS) {
            lists.push(self.rank(&terms(said), filters, only, REREAD_OTHER)?);
        }
        let mut joined: HashMap<u32, Ranked> = HashMap::new();
        for list in lists {
            for (position, mut ranked) in list.into_iter().enumerate() {
                let points = 1.0 / (RANK_DAMPING + position as f32);
                match joined.entry(ranked.number) {
                    Entry::Occupied(mut held) => held.get_mut().score += points,
                    Entry::Vacant(place) => {
                        ranked.score = points;
                        place.insert(ranked);
                    }
                }
            }
        }
        let mut out: Vec<Ranked> = joined.into_values().collect();
        out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.number.cmp(&b.number)));
        let best = out.first().map_or(1.0, |r| r.score);
        out.iter_mut().for_each(|r| r.score /= best);
        Ok(out)
    }

    /// The best units for `terms`, read in full and ordered by everything that is known of them.
    fn rank(
        &self,
        terms: &[QueryTerm],
        filters: &Filters,
        only: Option<u32>,
        reread: usize,
    ) -> Result<Vec<Ranked>, DataError> {
        let Some(weighted) = self.weigh(terms)? else { return Ok(Vec::new()) };
        let mut cursors = Vec::with_capacity(weighted.len());
        for w in &weighted {
            if let Some(cursor) = self.postings.cursor(&w.term)? {
                cursors.push((cursor, w.weight));
            }
        }
        let within = match only {
            Some(norm) => self.tables.units_of(norm)?,
            None => 0..self.tables.unit_count(),
        };
        let open = filters.is_open();
        let mut failure = None;
        // The units of a norm are together, and the filters look at the norm: it is judged once.
        let mut judged = (0..0, false);
        let judge = |doc| -> Result<(Range<u32>, bool), DataError> {
            let norm = self.tables.unit(doc)?.norm;
            Ok((self.tables.units_of(norm)?, filters.accept(&self.tables.row(norm)?)))
        };
        let hits = top_k(cursors, reread, within, |doc| {
            if !open && !judged.0.contains(&doc) {
                judged = judge(doc).unwrap_or_else(|e| {
                    failure = Some(e);
                    (doc..doc + 1, false)
                });
            }
            open || judged.1
        });
        if let Some(e) = failure {
            return Err(e);
        }
        self.reorder(hits, &weighted, filters.jurisdiction.is_some())
    }

    fn reorder(&self, hits: Vec<Hit>, weighted: &[Weighted], region: bool) -> Result<Vec<Ranked>, DataError> {
        let best = hits.first().map_or(1.0, |h| h.score.max(f64::MIN_POSITIVE));
        // Words the person wrote are the whole; those the lexicon added can make up for a missing one.
        let whole: f32 = weighted.iter().filter(|w| w.written).map(|w| w.weight).sum();
        let whole = if whole > 0.0 { whole } else { weighted.iter().map(|w| w.weight).sum() };
        let mut units = Vec::with_capacity(hits.len());
        for hit in hits {
            units.push((hit, self.tables.unit(hit.doc)?));
        }
        // In text order, neighbours share a decompressed block.
        units.sort_unstable_by_key(|(_, unit)| unit.at);
        let mut out = Vec::with_capacity(units.len());
        for (hit, unit) in units {
            let row = self.tables.row(unit.norm)?;
            let text = self.tables.text(unit.at, unit.len)?;
            let (present, focus, together) = density_full(&text, weighted);
            let relevance = 0.6 * (hit.score / best) as f32
                + 0.25 * (present / whole).min(1.0)
                + 0.15 * (together / whole).min(1.0);
            let score = relevance * authority::factor(&row, &unit, self.tables.times_named(unit.norm)?, region);
            out.push(Ranked { number: hit.doc, unit, text, score, focus });
        }
        out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.number.cmp(&b.number)));
        Ok(out)
    }

    fn found(&self, ranked: Ranked, cited: bool) -> Result<Found, DataError> {
        let Ranked { unit, text, score, focus, .. } = ranked;
        let norm = self.tables.norm(unit.norm)?;
        let (from, to) = snippet(&text, focus);
        let citation = if unit.label == Label::NONE {
            format!("{} ({})", cite_of(&norm, Label::NONE), unit.kind.slug())
        } else {
            cite_of(&norm, unit.label)
        };
        Ok(Found {
            citation,
            context: self.tables.context(unit.context)?,
            snippet: text[from..to].to_string(),
            offset: from,
            length: text.len(),
            cited,
            score,
            norm: describe(&norm, unit.source, unit.status),
        })
    }
}

fn density(text: &str, weighted: &[Weighted]) -> (f32, usize) {
    let (_, focus, together) = density_full(text, weighted);
    (together, focus)
}

/// Weight of the terms present, start of the window that gathers the most, and weight gathered there.
fn density_full(text: &str, weighted: &[Weighted]) -> (f32, usize, f32) {
    let mut places: Vec<(usize, usize, usize)> = Vec::new();
    let mut position = 0;
    let openings = text::Openings::of(weighted.iter().map(|w| w.term.as_str()));
    text::for_each_word(text, |start, _, word| {
        if let Some(term) = openings.may_hold(word).then(|| text::term(word)).flatten() {
            if let Some(which) = weighted.iter().position(|w| w.term == term) {
                places.push((position, start, which));
            }
        }
        position += 1;
    });
    let mut counts = vec![0u32; weighted.len()];
    let (mut low, mut sum) = (0, 0.0f32);
    let (mut together, mut focus) = (0.0f32, 0);
    for &(at, _, which) in &places {
        if counts[which] == 0 {
            sum += weighted[which].weight;
        }
        counts[which] += 1;
        while places[low].0 + WINDOW <= at {
            let gone = places[low].2;
            counts[gone] -= 1;
            if counts[gone] == 0 {
                sum -= weighted[gone].weight;
            }
            low += 1;
        }
        // The margin keeps rounding from moving the window to an equal one further down.
        if sum > together + 1e-3 {
            (together, focus) = (sum, places[low].1);
        }
    }
    let mut seen = vec![false; weighted.len()];
    places.iter().for_each(|p| seen[p.2] = true);
    let present = weighted.iter().zip(&seen).filter(|(_, s)| **s).map(|(w, _)| w.weight).sum();
    (present, focus, together)
}

/// Bounds of a literal piece of `text` around `focus`, cut between words.
fn snippet(text: &str, focus: usize) -> (usize, usize) {
    if text.len() <= SNIPPET {
        return (0, text.len());
    }
    // A little of what comes before, from the start of a line or of a word.
    let back = text.floor_char_boundary(focus.saturating_sub(60));
    let from = if back == 0 {
        0
    } else {
        text[back..focus].find('\n').or_else(|| text[back..focus].find(' ')).map_or(focus, |i| back + i + 1)
    };
    let limit = text.floor_char_boundary((from + SNIPPET).min(text.len()));
    let to = if limit == text.len() { limit } else { text[from..limit].rfind([' ', '\n']).map_or(limit, |i| from + i) };
    (from, to)
}
