use std::collections::BTreeMap;
use std::fs;

use super::*;
use crate::container::DataWriter;

/// SplitMix64: a fixed seed gives the same cases on every machine.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % u64::from(limit)) as u32
    }
}

type Lists = BTreeMap<String, BTreeMap<u32, u8>>;

/// Writes the lists to a file, reads them back and deletes it: the mapping outlives the name.
fn stored(name: &str, lists: &Lists, capacity: usize) -> Postings {
    let directory = std::env::temp_dir().join(format!("leyes-postings-{}-{name}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join("leyes.dat");
    let mut writer = DataWriter::create(&path, Vec::new()).unwrap();
    let mut builder = PostingsBuilder::new(&directory, capacity);
    for (term, docs) in lists {
        docs.iter().for_each(|(doc, impact)| builder.add(*doc, term, *impact).unwrap());
    }
    let stats = builder.finish(&mut writer).unwrap();
    assert_eq!(stats.terms, lists.len() as u64);
    assert_eq!(stats.postings, lists.values().map(|docs| docs.len() as u64).sum::<u64>());
    writer.finish().unwrap();
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 1, "a run was left");
    let postings = Postings::open(&DataFile::open(&path).unwrap()).unwrap();
    fs::remove_dir_all(&directory).unwrap();
    postings
}

fn random_list(random: &mut Random, docs: u32, len: u32) -> BTreeMap<u32, u8> {
    // Mostly low impacts and a few high ones, as in real text.
    let impact = |random: &mut Random| match random.below(20) {
        0 => 1 + random.below(255) as u8,
        _ => 1 + random.below(12) as u8,
    };
    (0..len).map(|_| (random.below(docs), impact(random))).collect()
}

#[test]
fn lists_come_back_identical_and_seek_lands_right() {
    let mut random = Random(1);
    let mut lists = Lists::new();
    for len in [1, 2, 127, 128, 129, 256, 1000, 5000] {
        lists.insert(format!("term{len}"), random_list(&mut random, 40_000, len));
    }
    lists.insert("exact".into(), (0..256).map(|doc| (doc, 3)).collect());
    lists.insert("far".into(), [(0, 1), (END - 1, 255)].into());
    let postings = stored("lists", &lists, 700);
    assert!(postings.cursor("absent").unwrap().is_none());
    assert_eq!(postings.terms().len(), lists.len());
    for (term, docs) in &lists {
        let start = postings.cursor(term).unwrap().unwrap();
        assert_eq!(start.count() as usize, docs.len());
        assert_eq!(Some(&start.term_max()), docs.values().max());
        let mut cursor = start.clone();
        for (doc, impact) in docs {
            assert_eq!((cursor.doc(), cursor.impact()), (*doc, *impact), "{term}");
            assert!(cursor.block_max() >= *impact && cursor.block_last() >= *doc);
            cursor.next();
        }
        assert_eq!((cursor.doc(), cursor.next(), cursor.seek(5)), (END, END, END));
        let mut cursor = start.clone();
        let mut target = 0;
        while target < 41_000 {
            let expected = docs.range(target..).next().map_or(END, |(doc, _)| *doc);
            assert_eq!(cursor.seek(target), expected, "{term} from {target}");
            target += 1 + random.below(900);
        }
    }
}

#[test]
fn a_repeated_pair_keeps_the_highest_impact() {
    let directory = std::env::temp_dir().join(format!("leyes-postings-{}-repeated", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join("leyes.dat");
    let mut writer = DataWriter::create(&path, Vec::new()).unwrap();
    let mut builder = PostingsBuilder::new(&directory, 2);
    for (doc, impact) in [(9, 4), (3, 7), (9, 200), (9, 5)] {
        builder.add(doc, "ley", impact).unwrap();
    }
    assert!(builder.add(END, "ley", 1).is_err());
    assert_eq!(builder.finish(&mut writer).unwrap(), PostingsStats { terms: 1, postings: 2 });
    writer.finish().unwrap();
    let postings = Postings::open(&DataFile::open(&path).unwrap()).unwrap();
    let mut cursor = postings.cursor("ley").unwrap().unwrap();
    assert_eq!((cursor.doc(), cursor.impact()), (3, 7));
    assert_eq!((cursor.next(), cursor.impact(), cursor.next()), (9, 200, END));
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_malformed_list_is_an_error() {
    let list = |len: u32, count: u32, rest: &[u8]| {
        let mut out = [len.to_le_bytes(), count.to_le_bytes()].concat();
        out.extend_from_slice(rest);
        out
    };
    let bad_offset = [&[9][..], &5u32.to_le_bytes(), &999u32.to_le_bytes(), &[0, 9]].concat();
    let bad_bits = [&[9][..], &5u32.to_le_bytes(), &0u32.to_le_bytes(), &[77, 9]].concat();
    for bytes in [vec![], vec![1; 8], list(9, u32::MAX, &[1]), list(19, 1, &bad_offset), list(19, 128, &bad_bits)] {
        assert!(matches!(Cursor::new(&bytes), Err(DataError::Damaged(_))), "{bytes:?}");
    }
}

fn brute_force(lists: &[(&BTreeMap<u32, u8>, f32)], k: usize, filter: impl Fn(u32) -> bool) -> Vec<Hit> {
    let mut scores: BTreeMap<u32, f64> = BTreeMap::new();
    for (docs, weight) in lists {
        for (doc, impact) in docs.iter().filter(|(doc, _)| filter(**doc)) {
            *scores.entry(*doc).or_default() += f64::from(*weight) * f64::from(*impact);
        }
    }
    let mut hits: Vec<Hit> = scores.into_iter().map(|(doc, score)| Hit { doc, score }).collect();
    hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.doc.cmp(&b.doc)));
    hits.truncate(k);
    hits
}

#[test]
fn wand_returns_what_brute_force_returns() {
    let mut random = Random(20_261_231);
    let mut lists = Lists::new();
    for n in 0..60 {
        let len = [3, 40, 300, 2000, 9000][n % 5];
        lists.insert(format!("t{n:02}"), random_list(&mut random, 20_000, len));
    }
    let postings = stored("wand", &lists, 10_000);
    for case in 0..200 {
        let terms = 1 + random.below(6);
        let chosen: Vec<(String, f32)> = (0..terms)
            .map(|_| (format!("t{:02}", random.below(60)), 0.1 + random.below(1000) as f32 / 97.0))
            .collect();
        let k = [1, 5, 10, 100][random.below(4) as usize];
        let modulus = 1 + random.below(3);
        let within = [0..u32::MAX, 5_000..9_000, 19_999..20_000][random.below(3) as usize].clone();
        let filter = |doc: u32| doc.is_multiple_of(modulus) && within.contains(&doc);
        let cursors = chosen.iter().map(|(t, w)| (postings.cursor(t).unwrap().unwrap(), *w)).collect();
        let expected: Vec<_> = chosen.iter().map(|(t, w)| (&lists[t], *w)).collect();
        assert_eq!(top_k(cursors, k, within.clone(), |doc| doc.is_multiple_of(modulus)), brute_force(&expected, k, filter), "case {case}: {chosen:?}");
    }
    let cursor = postings.cursor("t04").unwrap().unwrap();
    assert!(top_k(vec![(cursor.clone(), 1.0)], 0, 0..u32::MAX, |_| true).is_empty());
    assert!(top_k(vec![(cursor, f32::NAN)], 5, 0..u32::MAX, |_| true).is_empty());
    assert!(top_k(Vec::new(), 5, 0..u32::MAX, |_| true).is_empty());
}
