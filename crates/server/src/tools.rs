//! The four tools: what they accept and how a call reaches the engine.

use leyes_engine::model::{parse_day, Day, Rank, Relation, Status};
use leyes_engine::{Engine, Filters, Range, MOST_WORDINGS};
use serde::Serialize;
use serde_json::{json, Value};

use crate::protocol::RpcError;
use crate::render;

fn slugs<T: Copy>(all: &[T], slug: fn(T) -> &'static str) -> Vec<&'static str> {
    all.iter().map(|v| slug(*v)).collect()
}

fn tool(name: &str, title: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name, "title": title, "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required, "additionalProperties": false},
        "annotations": {"readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
    })
}

pub fn list() -> Value {
    let ranks = json!({"type": "array", "items": {"type": "string", "enum": slugs(Rank::ALL, Rank::slug)}});
    let day = |what: &str| json!({"type": "string", "description": format!("{what}, aaaa-mm-dd")});
    let place = json!({"type": "string", "description": "pe (nacional) o región, p. ej. pe-cus"});
    json!([
        tool("search_law", "Buscar", "Busca artículos de normas peruanas por pregunta o palabras. Devuelve cita, \
              fragmento literal, vigencia y fecha. Lee el artículo con read_law antes de citarlo.",
            json!({
                "query": {"type": "string"},
                "also": {"type": "array", "items": {"type": "string"}, "maxItems": MOST_WORDINGS,
                    "description": "Siempre que la pregunta sea de una persona: 2 o 3 formas de decirla con los términos de la ley, \
                        p. ej. «despido arbitrario indemnización». Acierta bastante más."},
                "limit": {"type": "integer", "minimum": 1, "maximum": 20, "default": 6},
                "norm": {"type": "string", "description": "Buscar solo en esta norma, p. ej. Código Civil"},
                "rank": ranks, "from": day("Publicada desde"), "to": day("Publicada hasta"),
                "status": {"type": "string", "enum": slugs(Status::ALL, Status::slug)},
                "jurisdiction": place,
            }), &["query"]),
        tool("read_law", "Leer", "Texto literal de una cita: «art. 1351 del Código Civil», «Ley 29733, art. 14», o una \
              norma entera por partes. Si no está o es ambigua, lo dice.",
            json!({
                "citation": {"type": "string"},
                "offset": {"type": "integer", "minimum": 0, "description": "next_offset de la respuesta anterior"},
                "limit": {"type": "integer", "minimum": 200, "maximum": 40000, "default": 6000},
            }), &["citation"]),
        tool("trace_law", "Rastrear", "Qué normas modifican, derogan, incorporan, reglamentan o citan una norma o \
              artículo, y a cuáles afecta, con el texto que lo dice.",
            json!({
                "citation": {"type": "string"},
                "relation": {"type": "string", "enum": slugs(Relation::ALL, Relation::slug)},
            }), &["citation"]),
        tool("law_coverage", "Cobertura", "Qué normas hay y cuáles faltan, por rango y periodo, con la fecha de corte. \
              Con un solo rango, año por año.",
            json!({"rank": ranks, "from": day("Desde"), "to": day("Hasta"), "jurisdiction": place}), &[]),
    ])
}

const MOST_QUESTION: usize = 4000;
const MOST_CITATION: usize = 500;
/// Filters: a norm, a date, a word from a list.
const MOST_FILTER: usize = 200;

fn text<'a>(args: &'a Value, name: &str, most: usize) -> Result<Option<&'a str>, RpcError> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.len() > most => Err(RpcError::params(format!("{name} is too long"))),
        Some(Value::String(s)) => Ok(Some(s.trim()).filter(|s| !s.is_empty())),
        Some(_) => Err(RpcError::params(format!("{name} must be a string"))),
    }
}

fn required<'a>(args: &'a Value, name: &str, most: usize) -> Result<&'a str, RpcError> {
    text(args, name, most)?.ok_or_else(|| RpcError::params(format!("{name} is required")))
}

fn wordings(args: &Value) -> Result<Vec<&str>, RpcError> {
    let wrong = || RpcError::params(format!("also must be a list of up to {MOST_WORDINGS} strings"));
    match args.get("also") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) if items.len() <= MOST_WORDINGS => {
            items.iter().map(|i| i.as_str().filter(|s| s.len() <= MOST_QUESTION).ok_or_else(wrong)).collect()
        }
        Some(_) => Err(wrong()),
    }
}

fn number(args: &Value, name: &str, default: usize) -> Result<usize, RpcError> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| RpcError::params(format!("{name} must be a whole number"))),
    }
}

fn day(args: &Value, name: &str) -> Result<Option<Day>, RpcError> {
    let Some(value) = text(args, name, MOST_FILTER)? else { return Ok(None) };
    parse_day(value).map(Some).ok_or_else(|| RpcError::params(format!("{name} must be yyyy-mm-dd")))
}

fn choice<T>(args: &Value, name: &str, parse: fn(&str) -> Option<T>) -> Result<Option<T>, RpcError> {
    let Some(value) = text(args, name, MOST_FILTER)? else { return Ok(None) };
    parse(value).map(Some).ok_or_else(|| RpcError::params(format!("unknown {name}: {value}")))
}

fn filters(args: &Value) -> Result<Filters, RpcError> {
    let mut ranks: Vec<Rank> = match args.get("rank") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|i| i.as_str().and_then(Rank::from_slug).ok_or_else(|| RpcError::params(format!("unknown rank: {i}"))))
            .collect::<Result<_, _>>()?,
        Some(_) => choice(args, "rank", Rank::from_slug)?.into_iter().collect(),
    };
    ranks.sort_unstable();
    ranks.dedup();
    Ok(Filters {
        ranks,
        from: day(args, "from")?,
        to: day(args, "to")?,
        status: choice(args, "status", Status::from_slug)?,
        jurisdiction: text(args, "jurisdiction", MOST_FILTER)?.map(str::to_lowercase),
        norm: text(args, "norm", MOST_FILTER)?.map(str::to_string),
    })
}

fn answer<T: Serialize>(value: &T, text: String) -> Result<Value, RpcError> {
    let structured = serde_json::to_value(value).map_err(|e| RpcError { code: -32603, message: e.to_string() })?;
    Ok(json!({"content": [{"type": "text", "text": text}], "structuredContent": structured, "isError": false}))
}

pub fn call(engine: &Engine, params: &Value) -> Result<Value, RpcError> {
    let name = params.get("name").and_then(Value::as_str).ok_or_else(|| RpcError::params("name is required"))?;
    let empty = json!({});
    let args = params.get("arguments").filter(|a| !a.is_null()).unwrap_or(&empty);
    if !args.is_object() {
        return Err(RpcError::params("arguments must be an object"));
    }
    let done = match name {
        "search_law" => {
            let (query, limit) = (required(args, "query", MOST_QUESTION)?, number(args, "limit", 6)?.clamp(1, 20));
            engine.search_said(query, &wordings(args)?, &filters(args)?, limit).map(|a| answer(&a, render::search(&a)))
        }
        "read_law" => {
            let range = Range { offset: number(args, "offset", 0)?, limit: number(args, "limit", 6000)?.min(40_000) };
            engine.read(required(args, "citation", MOST_CITATION)?, range).map(|a| answer(&a, render::read(&a)))
        }
        "trace_law" => {
            let relation = choice(args, "relation", Relation::from_slug)?;
            engine.trace(required(args, "citation", MOST_CITATION)?, relation).map(|a| answer(&a, render::trace(&a)))
        }
        "law_coverage" => {
            let a = engine.coverage(&filters(args)?);
            Ok(answer(&a, render::coverage(&a)))
        }
        _ => return Err(RpcError::params(format!("unknown tool: {name}"))),
    };
    // A damaged data file is a failure of the tool, which the model has to see, not one of the protocol.
    done.unwrap_or_else(|e| {
        Ok(json!({"content": [{"type": "text", "text": format!("No se pudo responder: {e}")}], "isError": true}))
    })
}
