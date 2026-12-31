//! Which law-rank norms the open corpus `legalize-pe` holds with a body.
use crate::norm;
use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;

/// `LEY-29733-2011.md` to its match key; `None` for other kinds of file.
pub fn file_key(name: &str) -> Option<(String, u32, u32)> {
    let (prefix, number) = name.strip_suffix(".md")?.split_once('-')?;
    let rank = match prefix {
        "LEY" => "ley",
        "DLEG" => "dleg",
        "DL" => "dley",
        "DU" => "du",
        "RL" => "rl",
        _ => return None,
    };
    norm::match_key(rank, number)
}

/// A file counts as text when something follows the front matter besides headings.
pub fn has_body(content: &str) -> bool {
    let body = content.splitn(3, "---").nth(2).unwrap_or("");
    body.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .map(|l| l.trim().len())
        .sum::<usize>()
        > 200
}

/// Keys of the national corpus, with whether each has a body.
pub fn keys(corpus: &Path) -> Result<HashMap<(String, u32, u32), bool>> {
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(corpus.join("pe")) else { return Ok(out) };
    for entry in entries {
        let entry = entry?;
        let Some(key) = file_key(&entry.file_name().to_string_lossy()) else { continue };
        let body = has_body(&std::fs::read_to_string(entry.path())?);
        *out.entry(key).or_insert(false) |= body;
    }
    Ok(out)
}
