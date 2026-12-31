//! `leyes-build --data <dir> --out <file> [--only elperuano]`: reads the sources and writes the single data file.

mod assemble;
mod congress;
mod elperuano;
mod entities;
mod identity;
mod jsonl;
mod legalize;
mod prepare;
mod record;
mod relations;
mod report;
mod sources;
mod split;

use anyhow::{bail, Context, Result};
use std::path::PathBuf;

const THREADS: usize = 4;

struct Options {
    data: PathBuf,
    out: PathBuf,
    only_elperuano: bool,
}

fn options() -> Result<Options> {
    let (mut data, mut out, mut only_elperuano) = (None, None, false);
    let mut args = std::env::args().skip(1);
    while let Some(name) = args.next() {
        let value = args.next().with_context(|| format!("{name} needs a value"))?;
        match (name.as_str(), value.as_str()) {
            ("--data", _) => data = Some(PathBuf::from(value)),
            ("--out", _) => out = Some(PathBuf::from(value)),
            ("--only", "elperuano") => only_elperuano = true,
            _ => bail!("unknown option: {name} {value}"),
        }
    }
    Ok(Options { data: data.context("--data is missing")?, out: out.context("--out is missing")?, only_elperuano })
}

fn main() -> Result<()> {
    let options = options()?;
    rayon::ThreadPoolBuilder::new().num_threads(THREADS).build_global()?;
    let loaded = sources::load(&options.data, options.only_elperuano)?;
    let mut report = report::Report::default();
    report.excluded = loaded.excluded;
    let merged = record::merge(loaded.candidates);
    assemble::write(&options.out, merged, loaded.denominators, &mut report)?;
    report.bytes = std::fs::metadata(&options.out)?.len();
    println!("{report}");
    Ok(())
}
