//! JSON-RPC 2.0 and the part of MCP a server of tools needs.

use leyes_engine::Engine;
use serde_json::{json, Value};

use crate::tools;

/// Versions this server speaks, newest first.
pub const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Normas del Perú, texto literal y sin conexión. Busca con search_law, lee el artículo \
completo con read_law antes de citarlo, y revisa cambios con trace_law. Copia la cita, la vigencia y los avisos de \
cada respuesta. Si algo no está, la respuesta lo dice: no lo completes de memoria.";

pub struct RpcError {
    pub code: i32,
    pub message: String,
}

impl RpcError {
    pub fn params(message: impl Into<String>) -> Self {
        RpcError { code: -32602, message: message.into() }
    }
}

fn failure(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// The reply to one line, or `None` when it asks for none.
pub fn handle(engine: &Engine, line: &[u8]) -> Option<Value> {
    let Ok(message) = serde_json::from_slice::<Value>(line) else {
        return Some(failure(Value::Null, -32700, "parse error"));
    };
    let Value::Array(batch) = message else { return handle_one(engine, &message) };
    if batch.is_empty() {
        return Some(failure(Value::Null, -32600, "empty batch"));
    }
    let replies: Vec<Value> = batch.iter().filter_map(|m| handle_one(engine, m)).collect();
    (!replies.is_empty()).then_some(Value::Array(replies))
}

fn handle_one(engine: &Engine, message: &Value) -> Option<Value> {
    let id = message.get("id").cloned();
    let valid_id = id.as_ref().is_none_or(|i| i.is_string() || i.is_number());
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        // A response to a request this server never made: nothing to say.
        if message.get("result").is_some() || message.get("error").is_some() {
            return None;
        }
        return Some(failure(id.filter(|_| valid_id).unwrap_or_default(), -32600, "invalid request"));
    };
    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || !valid_id {
        return Some(failure(id.filter(|_| valid_id).unwrap_or_default(), -32600, "invalid request"));
    }
    // Without an id it is a notification, which is never answered.
    let id = id?;
    let params = message.get("params").unwrap_or(&Value::Null);
    let result = match method {
        "initialize" => Ok(initialize(params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools::list()})),
        "tools/call" => tools::call(engine, params),
        _ => Err(RpcError { code: -32601, message: format!("unknown method: {method}") }),
    };
    Some(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(e) => failure(id, e.code, &e.message),
    })
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = VERSIONS.iter().find(|v| Some(**v) == asked).unwrap_or(&VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "leyes-mcp", "title": "Leyes del Perú", "version": env!("CARGO_PKG_VERSION")},
        "instructions": INSTRUCTIONS,
    })
}
