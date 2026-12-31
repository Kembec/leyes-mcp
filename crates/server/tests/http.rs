//! The HTTP transport, against the real program and an empty data file.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use leyes_engine::container::{DataWriter, Section};
use leyes_engine::layout;
use leyes_engine::model::Meta;
use leyes_engine::postings::PostingsBuilder;

fn data_file(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let path = directory.join(format!("{name}-{}.data", std::process::id()));
    let mut writer = DataWriter::create(&path, Vec::new()).unwrap();
    writer.push_text("\n").unwrap();
    PostingsBuilder::new(directory, 16).finish(&mut writer).unwrap();
    let meta = Meta {
        corpus: Vec::new(),
        cut: "2026-01-01".into(),
        built: "2026-01-01".into(),
        norms: 0,
        units: 0,
        edges: 0,
        terms: 0,
        official_denominators: Vec::new(),
        coverage: Vec::new(),
    };
    let (forward, back) = layout::encode_edges(0, &mut []).unwrap();
    for (section, bytes) in [
        (Section::Meta, layout::encode_meta(&meta).unwrap()),
        (Section::Norms, layout::encode_norms(&[], &[], &[0]).unwrap()),
        (Section::NormIndex, layout::encode_norm_index(&[]).unwrap()),
        (Section::Units, layout::encode_units(&[])),
        (Section::Contexts, layout::encode_contexts(&[""]).unwrap()),
        (Section::Citations, layout::encode_citations(&[]).unwrap()),
        (Section::Edges, forward),
        (Section::EdgesByTarget, back),
    ] {
        writer.begin(section).unwrap();
        writer.write_all(&bytes).unwrap();
    }
    writer.finish().unwrap();
    path
}

struct Running {
    child: Child,
    address: String,
    data: PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.data);
    }
}

fn start(name: &str, extra: &[&str], edge_key: &str) -> Running {
    let data = data_file(name);
    let mut child = Command::new(env!("CARGO_BIN_EXE_leyes-mcp"))
        .args(["--http", "127.0.0.1:0", "--data"])
        .arg(&data)
        .args(extra)
        .env("LEYES_EDGE_KEY", edge_key)
        .env_remove("LEYES_ALLOWED_ORIGINS")
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap()).read_line(&mut line).unwrap();
    let address = line.trim().rsplit(' ').next().unwrap().to_string();
    Running { child, address, data }
}

/// Status and whole response of one request.
fn send(server: &Running, start_line: &str, headers: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(&server.address).unwrap();
    let length = body.len();
    write!(stream, "{start_line} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: {length}\r\n{headers}\r\n")
        .unwrap();
    // A refusal may close the connection before the body is all sent.
    let _ = stream.write_all(body.as_bytes());
    let mut reply = Vec::new();
    let _ = stream.read_to_end(&mut reply);
    let reply = String::from_utf8_lossy(&reply).into_owned();
    (reply.split(' ').nth(1).unwrap().parse().unwrap(), reply)
}

const JSON: &str = "Content-Type: application/json\r\n";

#[test]
fn speaks_mcp_and_refuses_what_it_must() {
    let server = start("mcp", &["--burst", "100"], "");
    let post = |headers: &str, body: &str| send(&server, "POST /mcp", headers, body);
    let (status, reply) = post(JSON, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
    assert_eq!(status, 200);
    assert!(reply.contains("serverInfo") && reply.contains("no-store") && reply.contains("nosniff"));
    let (status, reply) = post(JSON, r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
    assert!(status == 200 && reply.contains("search_law"));
    assert_eq!(post(JSON, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).0, 202);
    let (status, reply) = send(&server, "GET /mcp", "", "");
    assert!(status == 405 && reply.contains("Allow: POST"));
    assert_eq!(post("", "{}").0, 415);
    assert_eq!(post(JSON, &" ".repeat(40_000)).0, 413);
    assert_eq!(post(JSON, "[]").0, 400);
    assert_eq!(post(&format!("{JSON}MCP-Protocol-Version: 1999-01-01\r\n"), "{}").0, 400);
    assert_eq!(post(&format!("{JSON}Origin: https://evil.example\r\n"), "{}").0, 403);
    let (status, reply) = send(&server, "GET /healthz", "", "");
    assert!(status == 200 && reply.contains(r#""norms":0"#));
    assert_eq!(send(&server, "GET /", "", "").0, 404);
}

#[test]
fn limits_after_the_burst() {
    let server = start("rate", &["--burst", "2", "--per-minute", "1"], "");
    let ping = || send(&server, "POST /mcp", JSON, r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
    assert_eq!((ping().0, ping().0), (200, 200));
    let (status, reply) = ping();
    assert!(status == 429 && reply.contains("Retry-After"));
}

#[test]
fn asks_for_the_edge_key() {
    let server = start("edge", &[], "test-value");
    let ping = |extra: &str| {
        send(&server, "POST /mcp", &format!("{JSON}{extra}"), r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#).0
    };
    assert_eq!(ping(""), 403);
    assert_eq!(ping("X-Edge-Key: wrong\r\n"), 403);
    assert_eq!(ping("X-Edge-Key: test-value\r\n"), 200);
}
