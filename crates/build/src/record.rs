//! What every reader produces: the facts about a norm and where its text is, without loading it.

use leyes_engine::model::{Day, Have, Rank, Source, Status, TextQuality};
use std::path::PathBuf;

/// Where the text of a candidate waits until the norm is written.
#[derive(Debug, Clone)]
pub enum TextAt {
    /// Markdown with front matter, from the open corpus.
    Legalize { path: PathBuf, third_party: bool },
    /// Text extracted from an official PDF; `part` is the byte range of this norm in the cleaned text.
    ElPeruano { path: PathBuf, part: Option<(usize, usize)> },
    /// Text that came inside a JSON line, compressed so that it can stay in memory.
    Packed(Vec<u8>),
    None,
}

/// How far a text can be relied on, the best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    Published,
    /// A third party's copy of the norm.
    Copy,
    /// A page of the gazette that mixes the norm with its neighbours.
    Page,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: String,
    pub rank: Rank,
    pub number: String,
    pub title: String,
    pub issuer: String,
    pub jurisdiction: String,
    pub published: Day,
    pub status: Status,
    pub status_basis: String,
    pub have: Have,
    pub source: Source,
    /// Anything but `Published` is only used when nothing else has the norm.
    pub origin: Origin,
    /// Position of this file when a source splits one norm across several; 0 when it does not.
    pub volume: u8,
    pub text: TextAt,
    pub notes: Vec<String>,
}

impl Candidate {
    /// Lower is better: has text, origin, consolidated, native.
    fn tier(&self) -> (bool, Origin, bool, bool) {
        (
            matches!(self.text, TextAt::None),
            self.origin,
            self.source.consolidated != Some(true),
            self.source.quality != TextQuality::Native,
        )
    }
}

/// One norm with its candidates in order of preference.
#[derive(Debug)]
pub struct Merged {
    pub candidates: Vec<Candidate>,
    /// The first `volumes` candidates together hold the text; the others are alternates.
    pub volumes: usize,
}

/// One entry per id: national norms first, then by jurisdiction, and inside each by rank and id.
pub fn merge(mut all: Vec<Candidate>) -> Vec<Merged> {
    all.sort_by(|a, b| {
        (&a.id, a.tier(), std::cmp::Reverse(a.source.retrieved), a.volume, &a.source.url).cmp(&(
            &b.id,
            b.tier(),
            std::cmp::Reverse(b.source.retrieved),
            b.volume,
            &b.source.url,
        ))
    });
    let mut out: Vec<Merged> = Vec::new();
    for candidate in all {
        match out.last_mut() {
            Some(last) if last.candidates[0].id == candidate.id => last.candidates.push(candidate),
            _ => out.push(Merged { candidates: vec![candidate], volumes: 1 }),
        }
    }
    for norm in &mut out {
        norm.volumes = volumes(&norm.candidates);
    }
    out.sort_by(|a, b| {
        let key = |m: &Merged| {
            let c = &m.candidates[0];
            (c.jurisdiction != "pe", c.jurisdiction.clone(), c.rank, c.id.clone())
        };
        key(a).cmp(&key(b))
    });
    out
}

/// Consecutive volumes 1, 2, 3… of the preferred tier belong to one text.
fn volumes(candidates: &[Candidate]) -> usize {
    let first = &candidates[0];
    if first.volume != 1 {
        return 1;
    }
    let same = candidates.iter().zip(1u8..);
    same.take_while(|(c, n)| c.volume == *n && c.tier() == first.tier()).count().max(1)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use leyes_engine::model::NO_DATE;

    pub fn candidate(id: &str, url: &str) -> Candidate {
        Candidate {
            id: id.into(),
            rank: Rank::Dleg,
            number: "295".into(),
            title: String::new(),
            issuer: String::new(),
            jurisdiction: "pe".into(),
            published: NO_DATE,
            status: Status::Unknown,
            status_basis: String::new(),
            have: Have::Text,
            source: Source {
                name: "test".into(),
                url: url.into(),
                retrieved: 10,
                sha256: String::new(),
                consolidated: None,
                updated: NO_DATE,
                quality: TextQuality::Native,
            },
            origin: Origin::Published,
            volume: 0,
            text: TextAt::Packed(Vec::new()),
            notes: Vec::new(),
        }
    }

    #[test]
    fn the_consolidated_text_wins_and_the_rest_are_alternates() {
        let mut official = candidate("pe:dleg:295", "b");
        official.source.consolidated = Some(true);
        let merged = merge(vec![candidate("pe:dleg:295", "a"), official]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].candidates[0].source.url, "b");
        assert_eq!((merged[0].volumes, merged[0].candidates.len()), (1, 2));
    }

    #[test]
    fn volumes_of_one_code_are_joined_in_order() {
        let mut second = candidate("pe:dleg:295", "a");
        second.volume = 2;
        let mut first = candidate("pe:dleg:295", "b");
        first.volume = 1;
        let merged = merge(vec![second, first]);
        assert_eq!(merged[0].volumes, 2);
        assert_eq!(merged[0].candidates[0].source.url, "b");
    }

    #[test]
    fn national_norms_come_first() {
        let mut regional = candidate("pe-cus:ord_reg:001-2013", "a");
        regional.jurisdiction = "pe-cus".into();
        regional.rank = Rank::Const;
        let merged = merge(vec![regional, candidate("pe:dleg:295", "b")]);
        assert_eq!(merged[0].candidates[0].jurisdiction, "pe");
    }
}
