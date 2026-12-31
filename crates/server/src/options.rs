//! Command line and environment of the program.

use std::ffi::OsString;
use std::path::PathBuf;

const USAGE: &str = "usage: leyes-mcp [--data FILE] [--http ADDR [--threads N] [--queue N] [--per-minute N] \
[--burst N] [--trust-proxy]]";

pub struct HttpOptions {
    pub address: String,
    pub threads: usize,
    pub queue: usize,
    pub per_minute: u32,
    pub burst: u32,
    /// Whether `CF-Connecting-IP` names the client; anyone can send it when no proxy overwrites it.
    pub trust_proxy: bool,
    pub origins: Vec<String>,
    pub edge_key: Option<String>,
}

pub struct Options {
    pub data: Option<PathBuf>,
    pub http: Option<HttpOptions>,
}

fn text(value: Option<OsString>) -> Result<String, String> {
    value.and_then(|v| v.into_string().ok()).ok_or_else(|| USAGE.to_string())
}

fn positive(value: Option<OsString>) -> Result<u32, String> {
    text(value)?.parse().ok().filter(|n| (1..=100_000).contains(n)).ok_or_else(|| USAGE.to_string())
}

pub fn parse() -> Result<Options, String> {
    let mut args = std::env::args_os().skip(1);
    let (mut data, mut address, mut trust_proxy, mut tuned) = (None, None, false, false);
    let (mut threads, mut queue, mut per_minute, mut burst) = (4, 64, 60, 20);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--data") => data = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
            Some("--http") => address = Some(text(args.next())?),
            Some("--trust-proxy") => (trust_proxy, tuned) = (true, true),
            Some("--threads") => (threads, tuned) = (positive(args.next())?.min(256), true),
            Some("--queue") => (queue, tuned) = (positive(args.next())?, true),
            Some("--per-minute") => (per_minute, tuned) = (positive(args.next())?, true),
            Some("--burst") => (burst, tuned) = (positive(args.next())?, true),
            _ => return Err(USAGE.to_string()),
        }
    }
    if tuned && address.is_none() {
        return Err(USAGE.to_string());
    }
    let listed = std::env::var("LEYES_ALLOWED_ORIGINS").unwrap_or_default();
    let http = address.map(|address| HttpOptions {
        address,
        threads: threads as usize,
        queue: queue as usize,
        per_minute,
        burst,
        trust_proxy,
        origins: listed.split(',').map(str::trim).filter(|o| !o.is_empty()).map(str::to_string).collect(),
        edge_key: std::env::var("LEYES_EDGE_KEY").ok().filter(|k| !k.is_empty()),
    });
    Ok(Options { data, http })
}
