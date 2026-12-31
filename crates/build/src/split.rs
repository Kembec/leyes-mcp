//! Shares out an official document that prints several norms, one after another, among those norms.
//!
//! A cut needs two signals: a title of its own that names the norm, and article numbers that start
//! again after it. A stretch where the numbers start again without a title that names one listed norm
//! belongs to nobody: citing the law for an article of its regulation is worse than not having it.

use leyes_engine::lexicon::NormRef;
use regex::Regex;
use std::ops::Range;

/// A stretch of the text; `norm` is the place in the list, `None` when it is not certain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub norm: Option<usize>,
    pub range: Range<usize>,
}

/// Longest run of articles taken for a decree that only approves the body that follows.
const APPROVING_MAX: usize = 12;
/// A run that starts above this number is not the beginning of a norm.
const FIRST_MAX: usize = 5;
/// A higher jump is a wrapped reference, not the next article.
const JUMP_MAX: usize = 40;

struct Patterns {
    article: Regex,
    named: Regex,
    lower: Regex,
    upper: Regex,
    regulation: Regex,
    own_title: Regex,
    enacts: Regex,
    recital: Regex,
}

impl Patterns {
    fn new() -> Self {
        let re = |p: &str| Regex::new(p).expect("fixed pattern");
        Self {
            article: re(r"(?i)^(?:art[íi]culo|art\.)\s+(?:(\d+)|único|primero)\s*(?:[º°o]?\s*[.\-–:º°]|$)"),
            named: re(concat!(
                r"(?:^|(\S+) )(?:LEY|DECRETO LEY|DECRETO LEGISLATIVO|DECRETO SUPREMO|DECRETO DE URGENCIA",
                r"|RESOLUCI[ÓO]N [A-ZÁÉÍÓÚÑ ]*?|D\. ?S\.?) ?(?:N ?[º°oO.]+)? ?([0-9]+(?:-[0-9]+)*)"
            )),
            lower: re("[a-záéíóúñ]{2}"),
            upper: re("[A-Z]{2}|^N ?[º°]"),
            regulation: re("^(?:REGLAMENTO|NORMAS REGLAMENTARIAS|LINEAMIENTOS|TEXTO [ÚU]NICO)"),
            own_title: re("^(?:REGLAMENTO|NORMAS REGLAMENTARIAS|DECRETO SUPREMO)"),
            enacts: re(r"^(?:DECRETA|SE RESUELVE)\b"),
            recital: re("^(?:CONSIDERANDO|RESUELVE)"),
        }
    }

    fn title(&self, line: &str) -> bool {
        self.upper.is_match(line) && !self.lower.is_match(line)
    }
}

/// Articles whose numbers grow; places are line numbers.
#[derive(Clone)]
struct Run {
    first: usize,
    start: usize,
    last: usize,
    highest: usize,
    count: usize,
}

impl Run {
    fn lines_per_article(&self) -> f32 {
        (self.last - self.start) as f32 / self.count as f32
    }
}

/// Consecutive title lines, joined.
struct Block {
    line: usize,
    text: String,
}

struct Stretch {
    norm: Option<usize>,
    from: usize,
    start: usize,
    runs: usize,
    articles: usize,
}

struct Named {
    line: usize,
    norm: Option<usize>,
}

struct Splitter<'a> {
    re: Patterns,
    lines: Vec<&'a str>,
    norms: &'a [NormRef],
}

/// Parts in the order of the text, covering all of it. `ordered` says that the document is a "texto
/// único ordenado": it opens with its own decree, which is the first norm of the list.
pub fn split(text: &str, norms: &[NormRef], ordered: bool) -> Vec<Part> {
    let mut starts = Vec::new();
    let mut at = 0;
    for line in text.split('\n') {
        starts.push(at);
        at += line.len() + 1;
    }
    let splitter = Splitter { re: Patterns::new(), lines: text.split('\n').map(str::trim).collect(), norms };
    let stretches = splitter.stretches(ordered);
    let ends = stretches.iter().skip(1).map(|s| starts[s.from]).chain([text.len()]);
    let parts = stretches.iter().zip(ends);
    parts.map(|(s, end)| Part { norm: s.norm, range: starts[s.from]..end }).collect()
}

impl Splitter<'_> {
    fn stretches(&self, ordered: bool) -> Vec<Stretch> {
        let runs = without_index(self.runs());
        let mut out: Vec<Stretch> = Vec::new();
        let mut unlisted = false;
        let mut from = 0;
        for run in &runs {
            let open = |norm, from| Stretch { norm, from, start: run.start, runs: 1, articles: run.count };
            if out.is_empty() {
                out.push(open(Some(self.opening(run, ordered)), 0));
            } else {
                match self.next(&out, from, run, &mut unlisted) {
                    Some((norm, line)) => out.push(open(norm, line)),
                    None => {
                        let current = out.last_mut().expect("there is a first stretch");
                        current.runs += 1;
                        current.articles += run.count;
                    }
                }
            }
            from = run.last + 1;
        }
        if out.is_empty() {
            out.push(Stretch { norm: Some(0), from: 0, start: 0, runs: 0, articles: 0 });
        }
        self.close_at_lost_titles(&mut out);
        out
    }

    fn runs(&self) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        let (mut enacted, mut titled) = (false, false);
        for (i, line) in self.lines.iter().enumerate() {
            enacted |= self.re.enacts.is_match(line);
            titled |= self.re.own_title.is_match(line) && self.re.title(line);
            let Some(found) = self.re.article.captures(line) else {
                continue;
            };
            let number = found.get(1).map_or(Some(1), |n| n.as_str().parse().ok());
            let Some(number) = number else { continue };
            match runs.last_mut() {
                Some(run)
                    if number != 1
                        && !enacted
                        && !(titled && number <= FIRST_MAX && number < run.highest) =>
                {
                    run.last = i;
                    run.count += 1;
                    if number > run.highest && number - run.highest < JUMP_MAX {
                        run.highest = number;
                    }
                }
                _ => runs.push(Run { first: number, start: i, last: i, highest: number, count: 1 }),
            }
            (enacted, titled) = (false, false);
        }
        runs
    }

    /// The norm of the first articles: the principal, unless the title just before names another law.
    fn opening(&self, run: &Run, ordered: bool) -> usize {
        let named = self.named(&self.blocks(0, run.start));
        let last = named.iter().rev().find_map(|n| n.norm);
        last.filter(|&n| !ordered && !self.is_decree(n)).unwrap_or(0)
    }

    /// Whom the run belongs to and the line where its text starts; `None` when it goes on with the
    /// current stretch.
    fn next(
        &self,
        done: &[Stretch],
        from: usize,
        run: &Run,
        unlisted: &mut bool,
    ) -> Option<(Option<usize>, usize)> {
        let current = done.last()?;
        let gap = &self.lines[from..run.start];
        let regulation = gap.iter().position(|l| self.re.regulation.is_match(l) && self.re.title(l));
        let regulation = regulation.map(|i| from + i);
        let enacts = gap.iter().any(|l| self.re.enacts.is_match(l));
        let recital = enacts || gap.iter().any(|l| self.re.recital.is_match(l));
        let decree = current.norm.is_some_and(|n| self.is_decree(n));
        // The decree and the body it approves, or a preliminary title and the first article.
        let short =
            current.norm.is_some() && (decree || current.runs == 1) && current.articles <= APPROVING_MAX;
        let free = |n: usize| done.iter().all(|s| s.norm != Some(n));
        let named = self.named(&self.blocks(from, run.start));
        let begins = run.first <= FIRST_MAX;
        let own = named.iter().find(|n| n.norm.is_some_and(free));
        let other = named.iter().find(|n| n.norm.is_none());
        // After the title of an unlisted norm, a listed number is the norm it replaces or orders.
        let own = own.filter(|own| begins && other.is_none_or(|other| own.line <= other.line));
        let titles = [regulation, own.map(|n| n.line), other.map(|n| n.line)];
        let line = titles.into_iter().flatten().min().unwrap_or(run.start);
        if let Some(own) = own {
            return Some((own.norm, line));
        }
        let ordered_text = regulation.is_some_and(|i| self.lines[i].starts_with("TEXTO"));
        let goes_on = if decree {
            !enacts || ordered_text || regulation.is_none() && current.runs == 1
        } else {
            regulation.is_none() && !recital
        };
        if short && other.is_none() && goes_on {
            return None;
        }
        // A regulation whose title gives no number: certain only when a single decree is left.
        let mut left = (0..self.norms.len()).filter(|&n| free(n) && self.is_decree(n));
        let titled = regulation.is_some_and(|i| self.re.own_title.is_match(self.lines[i]));
        if let (Some(only), None) = (left.next(), left.next()) {
            if titled && begins && other.is_none() && !*unlisted {
                return Some((Some(only), line));
            }
        }
        current.norm?;
        *unlisted |= other.is_some();
        Some((None, line))
    }

    /// A listed norm whose title is there but whose articles were not recognised ends the stretch before it.
    fn close_at_lost_titles(&self, out: &mut Vec<Stretch>) {
        let blocks = self.blocks(out[0].start, self.lines.len());
        let named = self.named(&blocks);
        for norm in 0..self.norms.len() {
            if out.iter().any(|s| s.norm == Some(norm)) {
                continue;
            }
            let Some(title) = named.iter().find(|n| n.norm == Some(norm)) else {
                continue;
            };
            let Some(k) = out.iter().rposition(|s| s.from <= title.line) else {
                continue;
            };
            if out[k].norm.is_some() && out[k].start < title.line {
                let lost = Stretch { norm: None, from: title.line, start: title.line, runs: 0, articles: 0 };
                out.insert(k + 1, lost);
            }
        }
    }

    fn blocks(&self, from: usize, to: usize) -> Vec<Block> {
        let title = |i: usize| i < to && self.re.title(self.lines[i]);
        let mut out = Vec::new();
        let mut i = from;
        while i < to {
            if !title(i) {
                i += 1;
                continue;
            }
            let line = i;
            let mut words: Vec<&str> = Vec::new();
            while title(i) || i < to && self.lines[i].is_empty() && title(i + 1) {
                words.extend(self.lines[i].split_whitespace());
                i += 1;
            }
            out.push(Block { line, text: words.join(" ") });
        }
        out
    }

    /// Numbers that a title gives as its own; «de la Ley N° …» and «aprobado por Decreto Supremo N° …»
    /// name another norm.
    fn named(&self, blocks: &[Block]) -> Vec<Named> {
        const REFERENCE: &[&str] = &["LA", "DEL", "EL", "POR", "MEDIANTE", "CON", "LAS", "DE", "Y", "AL"];
        let mut out = Vec::new();
        for block in blocks {
            for found in self.re.named.captures_iter(&block.text) {
                if found.get(1).is_some_and(|w| REFERENCE.contains(&w.as_str())) {
                    continue;
                }
                let norm = self.norms.iter().position(|n| same_number(&n.1, &found[2]));
                out.push(Named { line: block.line, norm });
            }
        }
        out
    }

    /// Numbered inside its sector (`016-2024-jus`), as decrees and resolutions are.
    fn is_decree(&self, norm: usize) -> bool {
        let number = &self.norms[norm].1;
        number.contains('-') && number.contains(|c: char| c.is_ascii_alphabetic())
    }
}

/// A table of contents repeats the articles of the run that follows, with hardly any lines between them.
fn without_index(runs: Vec<Run>) -> Vec<Run> {
    let runs: Vec<Run> = runs.into_iter().filter(|r| r.count < 5 || r.lines_per_article() >= 2.2).collect();
    let repeats = |k: usize, run: &Run| {
        runs[k + 1..].iter().take(2).any(|next| {
            let (a, b) = (run.highest as f32, next.highest as f32);
            run.count >= 10
                && run.lines_per_article() < 6.0
                && (0.75 * a..=1.3 * a).contains(&b)
                && run.lines_per_article() * 2.5 < next.lines_per_article()
        })
    };
    runs.iter().enumerate().filter(|(k, run)| !repeats(*k, run)).map(|(_, run)| run.clone()).collect()
}

/// `16-2024` and `016-2024-jus` are the same number; so are the years `97` and `1997`.
fn same_number(listed: &str, printed: &str) -> bool {
    let parts = |s: &str| s.split('-').filter_map(|p| p.parse::<u32>().ok()).collect::<Vec<_>>();
    let (a, b) = (parts(listed), parts(printed));
    a.len() == b.len()
        && a.iter()
            .zip(&b)
            .enumerate()
            .all(|(i, (x, y))| x == y || i > 0 && x % 100 == y % 100 && (*x < 100 || *y < 100))
}

#[cfg(test)]
#[path = "split_tests.rs"]
mod tests;
