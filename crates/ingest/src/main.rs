use anyhow::{bail, Context, Result};
use leyes_ingest::clock::Month;
use leyes_ingest::{build, fetch, http::Client, index, store::Layout};
use std::path::PathBuf;

const USAGE: &str = "usage: leyes-ingest [--data DIR] <command>
  index    [--from YYYYMM] [--to YYYYMM]   metadata, newest month first (--from is the newest)
  text     [--tiers 1,2,3] [--since YYYY-MM-DD] [--year YYYY]
  backfill                                 index, then text by priority, then build
  update                                   recent months again, new texts, build
  build    [--corpus DIR]                  records and coverage ledger, no network
  verify   [--sample 20] [--year YYYY]     check stored texts against their pages";

/// Oldest date whose supreme decrees and ordinances are worth asking for: earlier pages are a
/// page-layout conversion that yields no usable text.
const SINCE: &str = "2017-01-01";

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut option = |name: &str| -> Option<String> {
        let at = args.iter().position(|a| a == name)?;
        (at + 1 < args.len()).then(|| args.drain(at..at + 2).nth(1)).flatten()
    };
    let data = PathBuf::from(option("--data").unwrap_or_else(|| "data".into()));
    let corpus = option("--corpus").map_or_else(|| data.join("raw/legalize-pe"), PathBuf::from);
    let month = |v: Option<String>, default: Month| -> Result<Month> {
        v.map_or(Ok(default), |t| Month::parse(&t).context("expected YYYYMM"))
    };
    let from = month(option("--from"), Month::of_days_ago(0))?;
    let to = month(option("--to"), index::FLOOR)?;
    let tiers = option("--tiers").unwrap_or_else(|| "1,2,3".into());
    let sel = fetch::Selection {
        tiers: tiers.split(',').map(str::parse).collect::<Result<_, _>>()?,
        since: option("--since").unwrap_or_else(|| SINCE.into()),
        year: option("--year"),
    };
    let sample: usize = option("--sample").map_or(Ok(20), |s| s.parse())?;
    let [command] = args.as_slice() else { bail!("{USAGE}") };

    let layout = Layout { data };
    let rebuild = || build::run(&layout, &corpus);
    if command == "build" {
        return rebuild();
    }
    let _lock = layout.lock()?;
    let mut client = Client::default();
    fetch::entities(&mut client, &layout)?;
    match command.as_str() {
        "index" => index::fetch_range(&mut client, &layout, from, to, false),
        "text" => fetch::run(&mut client, &layout, &sel, || Ok(())),
        "backfill" => {
            index::fetch_range(&mut client, &layout, from, to, false)?;
            rebuild()?;
            fetch::run(&mut client, &layout, &sel, rebuild)
        }
        "update" => {
            // A week of overlap covers late uploads around the month boundary.
            let oldest = Month::of_days_ago(7);
            index::fetch_range(&mut client, &layout, Month::of_days_ago(0), oldest, true)?;
            let since = format!("{}-{:02}-01", oldest.year, oldest.month);
            fetch::run(&mut client, &layout, &fetch::Selection { since, ..sel }, || Ok(()))?;
            rebuild()
        }
        "verify" => fetch::verify(&mut client, &layout, sample, sel.year.as_deref()),
        _ => bail!("{USAGE}"),
    }
}
