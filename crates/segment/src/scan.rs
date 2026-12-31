//! Walks the lines once and decides which openings are units of the norm itself.

use crate::lines::{opening, Opening};
use crate::notes::article_notes;
use leyes_engine::model::{Label, LabelKind};
use leyes_engine::text::fold;
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

pub struct Found {
    pub range: Range<usize>,
    pub label: Label,
    pub context: String,
    pub heading: Option<Range<usize>>,
    /// Numbering restarts open a new run.
    pub run: usize,
    pub amends: bool,
    /// Opened by a note that repeals a range of articles.
    pub repealed: bool,
}

pub struct Scan {
    pub found: Vec<Found>,
    /// Where the norm ends: the text length, or the header of another norm glued to the page.
    pub end: usize,
}

struct Line<'a> {
    at: usize,
    text: &'a str,
}

/// Lines between a division heading and its first article; farther than this it was a reference.
const HEADING_REACH: usize = 14;
/// Articles looked ahead when a number jumps, to tell a gap from a reference.
const LOOKAHEAD: usize = 400;

static NORM_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\s#*_]*(?:LEY|DECRETO|RESOLUCI[OÓ]N|ORDENANZA|ACUERDO)\b[^a-záéíóú]{0,60}N\s?[°ºª.o]").expect("constant pattern")
});
static CLOSING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[\s#*_]*(?:comun[ií]quese|reg[ií]strese|publ[ií]quese|dado en|dada en|por tanto|mando se)").expect("constant pattern")
});
static RECITAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[\s#*_]*(?:considerando|vistos?\b|por cuanto|ha dado la|se resuelve|decreta)").expect("constant pattern")
});

pub fn scan(text: &str) -> Scan {
    let mut at = 0;
    let lines: Vec<Line> = text
        .split_inclusive('\n')
        .map(|raw| {
            let line = Line { at, text: raw.trim_end() };
            at += raw.len();
            line
        })
        .collect();
    let mut state = State::new(text, &lines);
    let mut end = text.len();
    let mut i = 0;
    while i < lines.len() {
        if state.other_norm(i) {
            end = lines[i].at;
            break;
        }
        state.step(i);
        i += 1;
    }
    state.close(end);
    Scan { found: state.found, end }
}

struct State<'a> {
    text: &'a str,
    lines: &'a [Line<'a>],
    /// Articles the lines could open, in order: (line, label).
    candidates: Vec<(usize, Label)>,
    next: usize,
    found: Vec<Found>,
    open: bool,
    run: usize,
    last: Option<Label>,
    group: Option<usize>,
    last_provision: u16,
    divisions: [String; 5],
    /// First heading line since the last unit; the unit ends there if another follows.
    heading_at: Option<usize>,
    /// Quotes opened and not closed inside an amendment.
    quote: bool,
    closed_by_signature: bool,
}

impl<'a> State<'a> {
    fn new(text: &'a str, lines: &'a [Line<'a>]) -> Self {
        let candidates = lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| match opening(l.text, false) {
                Some(Opening::Article { label, .. }) => Some((i, label)),
                _ => None,
            })
            .collect();
        State {
            text,
            lines,
            candidates,
            next: 0,
            found: Vec::new(),
            open: false,
            run: 0,
            last: None,
            group: None,
            last_provision: 0,
            divisions: Default::default(),
            heading_at: None,
            quote: false,
            closed_by_signature: false,
        }
    }

    fn step(&mut self, i: usize) {
        let line = &self.lines[i];
        while self.next < self.candidates.len() && self.candidates[self.next].0 <= i {
            self.next += 1;
        }
        if self.open && CLOSING.is_match(line.text) {
            self.closed_by_signature = true;
        }
        let opened = opening(line.text, self.group.is_some());
        match opened {
            Some(Opening::Article { label, quoted, rest }) => self.article(i, label, quoted, rest),
            Some(Opening::Provision { number, quoted, rest }) => self.provision(i, number, quoted, rest),
            Some(Opening::RepealedRange { first, last }) => self.repealed_range(i, first, last),
            Some(Opening::Group(group)) if !self.quote => {
                self.mark_heading(i);
                self.group = Some(group);
                self.last_provision = 0;
            }
            Some(Opening::Division { level, rest }) if !self.quote => {
                self.mark_heading(i);
                self.divisions[level] = self.division_name(i, rest);
                self.divisions[level + 1..].iter_mut().for_each(String::clear);
            }
            Some(Opening::Annex) if !self.quote && !self.found.is_empty() => {
                self.close(line.at);
                self.push(i, Label::NONE, None);
                self.run += 1;
                self.last = None;
                self.group = None;
                self.divisions = Default::default();
            }
            _ => {}
        }
        if self.quote && closes_quote(line.text) {
            self.quote = false;
        }
        if self.heading_at.is_some_and(|h| i - h > HEADING_REACH) {
            self.heading_at = None;
        }
    }

    fn mark_heading(&mut self, i: usize) {
        self.heading_at.get_or_insert(i);
    }

    fn article(&mut self, i: usize, label: Label, quoted: bool, rest: usize) {
        if self.quoted_amendment(i, label, quoted) || !self.plausible(label) {
            return;
        }
        let restart = self.last.is_some_and(|last| match (last.kind(), label.kind()) {
            (LabelKind::Arabic, LabelKind::Roman) => true,
            (a, b) => a == b && label.number() == 1 && label < last,
        });
        // A bare label repeated right away is the same article printed again, not a restart.
        if restart || (self.last == Some(label) && label.number() == 1 && !self.newer_version(label)) {
            self.run += 1;
        }
        self.group = None;
        self.last = Some(label);
        self.start(i, label, rest);
    }

    fn provision(&mut self, i: usize, number: u16, quoted: bool, rest: usize) {
        let Some(group) = self.group else { return };
        if quoted && self.amending() || self.quote && number != self.last_provision + 1 {
            self.quote |= quoted && !closes_quote(self.lines[i].text);
            return;
        }
        if number > self.last_provision + 3 || number != 0 && number < self.last_provision {
            return;
        }
        self.quote = false;
        self.last_provision = number;
        self.start(i, Label::provision(group, number), rest);
    }

    fn repealed_range(&mut self, i: usize, first: u16, last: u16) {
        let end = (i + 6).min(self.lines.len());
        let stop = (i..end).find(|&j| self.lines[j].text.ends_with('.')).unwrap_or(i);
        let close = self.lines[stop].at + self.lines[stop].text.len();
        self.close(self.lines[i].at);
        for number in first..=last {
            self.push(i, Label::arabic(number, None), None);
            if let Some(f) = self.found.last_mut() {
                f.range.end = close;
                f.repealed = true;
            }
        }
        self.open = false;
        self.last = Some(Label::arabic(last, None));
    }

    /// The text of another norm's article, quoted by the article that amends it.
    fn quoted_amendment(&mut self, i: usize, label: Label, quoted: bool) -> bool {
        let follows = self.last.is_some_and(|l| label.kind() == l.kind() && label.number() == l.number() + 1);
        if self.quote {
            if follows && !quoted && self.group.is_none() {
                self.quote = false;
                return false;
            }
            return true;
        }
        if !quoted || !self.amending() {
            return false;
        }
        let introduced = self.lines[..i].iter().rev().find(|l| !l.text.is_empty()).is_some_and(|l| l.text.ends_with(':'));
        let already = self.found.last().is_some_and(|f| f.amends);
        if !introduced && (!already || follows) {
            return false;
        }
        if let Some(f) = self.found.last_mut() {
            f.amends = true;
        }
        self.quote = !closes_quote(self.lines[i].text);
        true
    }

    /// Whether the open unit says it changes another norm, before any editorial note.
    fn amending(&self) -> bool {
        let Some(f) = self.found.last().filter(|_| self.open) else { return false };
        let body = &self.text[f.range.start..];
        let mut cut = body.len().min(1200);
        while !body.is_char_boundary(cut) {
            cut -= 1;
        }
        let body = &body[..cut];
        let own = body.split("(*").next().unwrap_or(body);
        fold(own).split(' ').take(120).any(|w| {
            ["modific", "incorpor", "sustit", "agreg", "adicion", "reempl"].iter().any(|v| w.starts_with(v))
        })
    }

    fn newer_version(&self, label: Label) -> bool {
        let Some(f) = self.found.last().filter(|f| f.label == label) else { return false };
        let end = self.lines.get(self.candidates.get(self.next.saturating_sub(1)).map_or(0, |c| c.0));
        let end = end.map_or(self.text.len(), |l| l.at).max(f.range.start);
        !article_notes(self.text, f.range.start..end).is_empty()
    }

    fn plausible(&self, label: Label) -> bool {
        let Some(last) = self.last else { return true };
        if last.kind() != label.kind() || label.number() == 1 && label.suffix().is_none() {
            return true;
        }
        if label <= last {
            return label == last && self.newer_version(label);
        }
        if label.number() <= last.number() + 1 {
            return true;
        }
        // A jump is real only if the number that should come next does not show up later in the run.
        !self.candidates[self.next..]
            .iter()
            .take(LOOKAHEAD)
            .take_while(|c| c.1.number() != 1)
            .any(|c| c.1.kind() == label.kind() && c.1.number() == last.number() + 1)
    }

    fn start(&mut self, i: usize, label: Label, rest: usize) {
        let end = self.heading_at.map_or(self.lines[i].at, |h| self.lines[h].at);
        self.close(end);
        let heading = self.heading(i, rest);
        self.push(i, label, heading);
    }

    fn push(&mut self, i: usize, label: Label, heading: Option<Range<usize>>) {
        let context = if label.kind() == LabelKind::Provision {
            String::new()
        } else {
            let named: Vec<&str> = self.divisions.iter().map(String::as_str).filter(|d| !d.is_empty()).collect();
            named.join(" > ")
        };
        let at = self.lines[i].at;
        self.found.push(Found {
            range: at..at,
            label,
            context,
            heading,
            run: self.run,
            amends: false,
            repealed: false,
        });
        self.open = true;
        self.heading_at = None;
        self.closed_by_signature = false;
    }

    fn close(&mut self, end: usize) {
        if let Some(f) = self.found.last_mut().filter(|_| self.open) {
            f.range.end = f.range.start + self.text[f.range.start..end.max(f.range.start)].trim_end().len();
        }
        self.open = false;
    }

    /// The article's title: what follows the label when the next sentence starts on its own line.
    fn heading(&self, i: usize, rest: usize) -> Option<Range<usize>> {
        let start = self.lines[i].at + rest;
        let mut end = self.lines[i].at + self.lines[i].text.len();
        for next in self.lines[i + 1..].iter().take(3) {
            let so_far = self.text.get(start..end)?.trim_end_matches(['*', '_', ' ']);
            if so_far.is_empty() || so_far.starts_with("(*") || so_far.ends_with([':', ',', ';']) || so_far.len() > 200 {
                return None;
            }
            let body = next.text.trim_start_matches(['*', '_', ' ']);
            let wraps = body.starts_with(char::is_lowercase) && !body.starts_with("a)") || so_far.ends_with('-');
            if !wraps {
                let title = body.is_empty() || !so_far.ends_with('.') || so_far.len() < 90;
                return title.then(|| start..start + so_far.len());
            }
            end = next.at + next.text.len();
        }
        None
    }

    fn division_name(&self, i: usize, rest: usize) -> String {
        let line = self.lines[i].text;
        let clean = |s: &str| s.trim_matches([' ', '#', '*', '_', '.', ':', '-', '–', '\t']).to_string();
        let mut name = clean(line);
        if clean(&line[rest..]).is_empty() {
            for next in self.lines[i + 1..].iter().filter(|l| !l.text.is_empty()).take(3) {
                let upper = !next.text.chars().any(char::is_lowercase);
                let first = name == clean(line);
                if opening(next.text, true).is_some() || next.text.starts_with('(') || !upper && !first {
                    break;
                }
                name = format!("{name}{} {}", if first { ":" } else { "" }, clean(next.text));
                if !upper {
                    break;
                }
            }
        }
        name
    }

    /// Two short norms printed on one page: the second starts at its header, after the first was
    /// signed and before its own recitals. A body approved by a decree has no recitals of its own.
    fn other_norm(&self, i: usize) -> bool {
        let line = self.lines[i].text;
        if !self.closed_by_signature || self.quote || line.len() > 140 || !NORM_HEADER.is_match(line) {
            return false;
        }
        let ahead = &self.lines[i + 1..];
        let first = ahead.iter().position(|l| matches!(opening(l.text, false), Some(Opening::Article { .. })));
        let recital = ahead.iter().take(first.unwrap_or(60)).any(|l| RECITAL.is_match(l.text));
        // A code printed after its enabling laws is the norm people cite: keep going until it.
        let upcoming = longest_run(&self.candidates[self.next.min(self.candidates.len())..]);
        recital && upcoming <= self.found.len().max(crate::APPROVING_MAX)
    }
}

fn longest_run(candidates: &[(usize, Label)]) -> usize {
    let (mut best, mut size) = (0, 0);
    for (_, label) in candidates {
        size = if label.number() == 1 { 1 } else { size + 1 };
        best = best.max(size);
    }
    best
}

fn closes_quote(line: &str) -> bool {
    let body = line.trim_end_matches(['.', ' ', '*', '_', ';', ',']);
    let closing = line.matches('”').count() + line.matches('»').count();
    let opening = line.matches('“').count() + line.matches('«').count();
    closing > opening || body.ends_with(['”', '»']) || body.len() > 1 && body.ends_with('"')
}
