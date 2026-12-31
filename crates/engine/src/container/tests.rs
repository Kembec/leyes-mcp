use std::fs;
use std::io::Write;
use std::path::PathBuf;

use super::*;

/// A directory of its own for each test, deleted at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("leyes-container-{}-{name}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }

    fn file(&self) -> PathBuf {
        self.0.join("leyes.dat")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn articles() -> Vec<String> {
    let article = |n: u32| {
        let noise = n.wrapping_mul(2_654_435_761);
        format!("Artículo {n}.- El contrato de garantía «{noise:x}» se perfecciona según el año {}.\n", noise % 977)
    };
    (0..3000).map(article).collect()
}

/// Writes a sample file and returns where each article went.
fn write_sample(path: &Path) -> Vec<(u64, String)> {
    let articles = articles();
    let samples: Vec<&str> = articles.iter().map(String::as_str).collect();
    let dictionary = train_dictionary(&samples, 4096);
    assert!(dictionary.len() >= 1024);
    let mut writer = DataWriter::create(path, dictionary).unwrap();
    writer.begin(Section::Meta).unwrap();
    writer.write_all(b"meta").unwrap();
    let placed = articles.into_iter().map(|a| (writer.push_text(&a).unwrap(), a)).collect();
    writer.begin(Section::Units).unwrap();
    writer.write_all(&vec![7u8; 200_000]).unwrap();
    assert!(!path.exists());
    writer.finish().unwrap();
    placed
}

fn read_all(file: &DataFile, placed: &[(u64, String)]) -> Result<(), DataError> {
    file.section(Section::Meta)?;
    file.section(Section::Units)?;
    file.section(Section::TextDictionary)?;
    for (at, text) in placed {
        assert_eq!(&file.text(*at, text.len() as u32)?, text);
    }
    Ok(())
}

#[test]
fn sections_and_text_come_back_identical() {
    let scratch = Scratch::new("round-trip");
    let placed = write_sample(&scratch.file());
    let file = DataFile::open(&scratch.file()).unwrap();
    read_all(&file, &placed).unwrap();
    assert_eq!(file.section(Section::Meta).unwrap().as_ref(), b"meta");
    assert_eq!(file.bytes(Section::Units, 199_990, 10).unwrap(), [7; 10]);
    let whole: String = placed.iter().map(|(_, text)| text.as_str()).collect();
    assert!(whole.len() > 3 * TEXT_BLOCK);
    assert_eq!(file.text(0, whole.len() as u32).unwrap(), whole);
    assert_eq!(file.text(whole.len() as u64, 0).unwrap(), "");
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1, "a temporary file was left");
}

#[test]
fn addresses_outside_the_data_are_errors() {
    let scratch = Scratch::new("range");
    write_sample(&scratch.file());
    let file = DataFile::open(&scratch.file()).unwrap();
    let end = file.text_len().unwrap();
    for (at, len) in [(end, 1), (u64::MAX, 1), (0, u32::MAX), (4, 1)] {
        assert!(matches!(file.text(at, len), Err(DataError::OutOfRange)), "{at} {len}");
    }
    assert!(matches!(file.bytes(Section::Meta, 3, 2), Err(DataError::OutOfRange)));
    assert!(matches!(file.bytes(Section::Meta, u64::MAX, 2), Err(DataError::OutOfRange)));
    assert!(matches!(file.section(Section::Edges), Err(DataError::MissingSection(Section::Edges))));
}

#[test]
fn a_cut_empty_or_foreign_file_does_not_open() {
    let scratch = Scratch::new("cut");
    write_sample(&scratch.file());
    let good = fs::read(scratch.file()).unwrap();
    let open = |bytes: &[u8]| {
        let path = scratch.0.join("changed.dat");
        fs::write(&path, bytes).unwrap();
        DataFile::open(&path).err().expect("it opened")
    };
    for len in [0, 1, 63, 64, 65, good.len() / 2, good.len() - 1] {
        assert!(matches!(open(&good[..len]), DataError::Truncated { .. }), "{len}");
    }
    let mut longer = good.clone();
    longer.push(0);
    assert!(matches!(open(&longer), DataError::Damaged(_)));
    let mut other = good.clone();
    other[8] = 9;
    assert!(matches!(open(&other), DataError::Version { found: 9 }));
    other[0] = b'X';
    assert!(matches!(open(&other), DataError::NotADataFile));
}

#[test]
fn an_altered_byte_is_an_error_wherever_it_is() {
    let scratch = Scratch::new("altered");
    let placed = write_sample(&scratch.file());
    let good = fs::read(scratch.file()).unwrap();
    let path = scratch.0.join("changed.dat");
    let spots = (12..HEADER).chain((HEADER..good.len()).step_by(good.len() / 60)).chain([good.len() - 1]);
    for at in spots {
        let mut bad = good.clone();
        bad[at] ^= 0x10;
        fs::write(&path, &bad).unwrap();
        let result = DataFile::open(&path).and_then(|file| read_all(&file, &placed));
        assert!(matches!(result, Err(DataError::Damaged(_))), "byte {at}: {result:?}");
    }
}

#[test]
fn an_abandoned_or_misused_writer_leaves_no_file() {
    let scratch = Scratch::new("abandoned");
    let mut writer = DataWriter::create(&scratch.file(), Vec::new()).unwrap();
    assert!(writer.write_all(b"x").is_err());
    writer.push_text("ley").unwrap();
    writer.begin(Section::Meta).unwrap();
    assert!(matches!(writer.push_text("ley"), Err(DataError::Misuse(_))));
    assert!(matches!(writer.begin(Section::Meta), Err(DataError::Misuse(_))));
    drop(writer);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
}
