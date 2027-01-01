//! Streamable HTTP transport of MCP: no sessions, no event streams.

use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::mpsc::{sync_channel, TrySendError};
use std::sync::Mutex;
use std::thread;
use std::time::Instant;

use leyes_engine::Engine;
use serde_json::{json, Value};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::compress;
use crate::limit::{client_key, Limiter};
use crate::options::HttpOptions;
use crate::protocol;

const MOST_BODY: usize = 32 * 1024;
/// Bytes of a refused body that are read just to throw them away.
const MOST_DISCARDED: u64 = 256 * 1024;
const MOST_READ: u64 = 12_000;
const MOST_CLIENTS: usize = 20_000;

struct Reply {
    status: u16,
    body: Vec<u8>,
    headers: Vec<(&'static str, String)>,
}

impl Reply {
    fn empty(status: u16) -> Self {
        Reply { status, body: Vec::new(), headers: Vec::new() }
    }

    fn json(status: u16, value: &Value) -> Self {
        let body = value.to_string().into_bytes();
        Reply { status, body, headers: vec![("Content-Type", "application/json".into())] }
    }

    fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    /// Compresses a large body if the client can read it, and says how many bytes the body takes on the network: a
    /// proxy that decompresses on its own could not count them.
    fn packed(mut self, accepted: Option<&str>) -> Self {
        if self.body.len() > compress::MOST_PLAIN {
            self = self.with("Vary", "Accept-Encoding");
            if let Some(Ok(body)) = accepted.filter(|a| compress::accepts_gzip(a)).map(|_| compress::gzip(&self.body)) {
                self.body = body;
                self = self.with("Content-Encoding", "gzip");
            }
        }
        let bytes = self.body.len().to_string();
        self.with("X-Body-Bytes", bytes)
    }

    fn send(self, request: Request) {
        let mut response = Response::from_data(self.body).with_status_code(self.status);
        let fixed = [("Cache-Control", "no-store"), ("X-Content-Type-Options", "nosniff")];
        for (name, value) in fixed.into_iter().chain(self.headers.iter().map(|(n, v)| (*n, v.as_str()))) {
            if let Ok(header) = Header::from_bytes(name, value) {
                response.add_header(header);
            }
        }
        // A client that left is not a failure of the server.
        let _ = request.respond(response);
    }
}

struct Service<'a> {
    engine: &'a Engine,
    options: &'a HttpOptions,
    limiter: Mutex<Limiter>,
}

fn header<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    request.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str())
}

/// Takes the same time wherever the first difference is.
fn same_secret(given: &[u8], expected: &[u8]) -> bool {
    let differ = expected.iter().enumerate().fold(0u8, |d, (i, b)| d | (b ^ given.get(i).copied().unwrap_or(0)));
    std::hint::black_box(differ) == 0 && given.len() == expected.len()
}

fn chunked(request: &Request) -> bool {
    header(request, "Transfer-Encoding").is_some()
}

/// The body, or the reply that refuses it.
fn body(request: &mut Request) -> Result<Vec<u8>, Reply> {
    if request.body_length().is_some_and(|n| n > MOST_BODY) {
        return Err(Reply::empty(413));
    }
    let mut body = Vec::new();
    let read = request.as_reader().take(MOST_BODY as u64 + 1).read_to_end(&mut body);
    if read.is_err() {
        return Err(Reply::empty(400));
    }
    if body.len() > MOST_BODY {
        return Err(Reply::empty(413));
    }
    Ok(body)
}

/// Caps what one `read_law` call returns over the network.
fn cap_read(message: &mut Value) {
    if message["method"] != "tools/call" || message["params"]["name"] != "read_law" {
        return;
    }
    if message["params"]["arguments"]["limit"].as_u64().is_some_and(|n| n > MOST_READ) {
        message["params"]["arguments"]["limit"] = json!(MOST_READ);
    }
}

impl Service<'_> {
    fn client(&self, request: &Request) -> IpAddr {
        let forwarded = header(request, "CF-Connecting-IP").filter(|_| self.options.trust_proxy);
        let ip = forwarded.and_then(|v| v.trim().parse().ok());
        client_key(ip.or_else(|| request.remote_addr().map(|a| a.ip())).unwrap_or(Ipv4Addr::UNSPECIFIED.into()))
    }

    fn health(&self) -> Reply {
        let meta = self.engine.meta();
        Reply::json(200, &json!({"cut": meta.cut, "norms": meta.norms}))
    }

    fn route(&self, request: &mut Request) -> Reply {
        match (request.url().split('?').next().unwrap_or_default(), request.method()) {
            ("/healthz", Method::Get) => self.health(),
            ("/mcp", _) => self.mcp(request),
            _ => Reply::empty(404),
        }
    }

    fn mcp(&self, request: &mut Request) -> Reply {
        let Some(origin) = header(request, "Origin").map(str::to_string) else {
            return self.post(request);
        };
        if !self.options.origins.contains(&origin) {
            return Reply::empty(403);
        }
        let reply = if *request.method() == Method::Options {
            Reply::empty(204).with("Access-Control-Allow-Methods", "POST").with(
                "Access-Control-Allow-Headers",
                "Content-Type, Accept, MCP-Protocol-Version",
            )
        } else {
            self.post(request)
        };
        reply.with("Access-Control-Allow-Origin", origin).with("Vary", "Origin")
    }

    fn post(&self, request: &mut Request) -> Reply {
        if *request.method() != Method::Post {
            return Reply::empty(405).with("Allow", "POST");
        }
        if let Some(key) = &self.options.edge_key {
            if !header(request, "X-Edge-Key").is_some_and(|given| same_secret(given.as_bytes(), key.as_bytes())) {
                return Reply::empty(403);
            }
        }
        let client = self.client(request);
        let taken = match self.limiter.lock() {
            Ok(mut limiter) => limiter.take(client, Instant::now()),
            Err(_) => return Reply::empty(500),
        };
        if let Err(wait) = taken {
            return Reply::empty(429).with("Retry-After", wait.to_string());
        }
        let media = header(request, "Content-Type").and_then(|v| v.split(';').next());
        if !media.is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json")) {
            return Reply::empty(415);
        }
        if header(request, "MCP-Protocol-Version").is_some_and(|v| !protocol::VERSIONS.contains(&v.trim())) {
            return Reply::empty(400);
        }
        match body(request) {
            Ok(body) => self.answer(&body),
            Err(refusal) => refusal,
        }
    }

    fn answer(&self, body: &[u8]) -> Reply {
        let capped = match serde_json::from_slice::<Value>(body) {
            Ok(Value::Array(_)) => return Reply::json(400, &json!({"error": "batches are not accepted"})),
            Ok(mut message) => {
                cap_read(&mut message);
                message.to_string().into_bytes()
            }
            // The protocol words the parse error.
            Err(_) => body.to_vec(),
        };
        match protocol::handle(self.engine, &capped) {
            Some(reply) => Reply::json(200, &reply),
            None => Reply::empty(202),
        }
    }

    fn handle(&self, mut request: Request) {
        let reply = self.route(&mut request);
        finish(request, reply);
    }
}

/// An unread chunked body would be parsed as the next request on the connection, so it is discarded first.
/// Bodies with a length are discarded by `tiny_http` itself.
fn finish(mut request: Request, reply: Reply) {
    if chunked(&request) {
        // A body without end must not hold the thread. What is left over is read as a bad request and closes it.
        let _ = io::copy(&mut request.as_reader().take(MOST_DISCARDED), &mut io::sink());
    }
    let reply = reply.packed(header(&request, "Accept-Encoding"));
    reply.send(request);
}

fn busy(request: Request) {
    finish(request, Reply::empty(503).with("Retry-After", "1"));
}

/// Headers and body leave in two writes. Without this the second waits 40 ms for the other side to confirm the first.
/// Accepted connections inherit it from the listener.
fn listen(address: &str) -> io::Result<Server> {
    let listener = TcpListener::bind(address)?;
    socket2::SockRef::from(&listener).set_tcp_nodelay(true)?;
    Server::from_listener(listener, None).map_err(io::Error::other)
}

pub fn serve(engine: &Engine, options: &HttpOptions) -> io::Result<()> {
    let server = listen(&options.address)?;
    let limiter = Limiter::new(options.per_minute, options.burst, MOST_CLIENTS, Instant::now());
    let service = Service { engine, options, limiter: Mutex::new(limiter) };
    let (work, waiting) = sync_channel::<Request>(options.queue);
    // Refusing drains a body, which a slow client can stretch: it must not hold the accepting thread.
    let (refuse, refused) = sync_channel::<Request>(options.queue);
    let waiting = Mutex::new(waiting);
    eprintln!("leyes-mcp: listening on {}", server.server_addr());
    thread::scope(|scope| {
        for _ in 0..options.threads {
            scope.spawn(|| loop {
                let next = match waiting.lock() {
                    Ok(queue) => queue.recv(),
                    Err(_) => return,
                };
                let Ok(request) = next else { return };
                service.handle(request);
            });
        }
        scope.spawn(move || refused.into_iter().for_each(busy));
        let failed = loop {
            let request = match server.recv() {
                Ok(request) => request,
                Err(e) => break e,
            };
            let Err(TrySendError::Full(request) | TrySendError::Disconnected(request)) = work.try_send(request) else {
                continue;
            };
            if let Err(TrySendError::Full(request)) = refuse.try_send(request) {
                busy(request);
            }
        };
        // The threads end once their queues have no sender.
        drop((work, refuse));
        Err(failed)
    })
}
