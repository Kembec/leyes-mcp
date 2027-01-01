//! `leyes-mcp`: answers MCP requests on standard input, one JSON message per line, or over HTTP with `--http`.

mod compress;
mod http;
mod limit;
mod options;
mod protocol;
mod render;
mod tools;

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use leyes_engine::Engine;

use options::HttpOptions;

const DATA_NAME: &str = "leyes.data";

/// `--data PATH`, then `LEYES_DATA`, then `leyes.data` next to the program.
fn data_path(given: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(path) = given {
        return Ok(path);
    }
    if let Some(path) = std::env::var_os("LEYES_DATA").filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    let program = std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| e.to_string())?;
    Ok(program.with_file_name(DATA_NAME))
}

fn serve(engine: &Engine) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        if let Some(reply) = protocol::handle(engine, &line) {
            serde_json::to_writer(&mut output, &reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}

fn open() -> Result<(Engine, Option<HttpOptions>), String> {
    let options = options::parse()?;
    let path = data_path(options.data)?;
    let engine = Engine::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((engine, options.http))
}

fn main() -> ExitCode {
    let (engine, http) = match open() {
        Ok(opened) => opened,
        Err(message) => {
            eprintln!("leyes-mcp: {message}");
            return ExitCode::from(2);
        }
    };
    let served = match &http {
        Some(options) => http::serve(&engine, options),
        None => serve(&engine),
    };
    match served {
        Ok(()) => ExitCode::SUCCESS,
        // The client left: that is how a session ends.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("leyes-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}
