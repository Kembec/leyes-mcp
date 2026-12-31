//! Decoder for the `.data` answers of the site (React Router turbo-stream): a flat array where
//! objects are `{"_<key index>": <value index>}` and negative indexes stand for empty values.
use anyhow::{anyhow, Result};
use serde_json::{Map, Value};

fn expand(table: &[Value], index: i64, depth: u8) -> Value {
    let Some(item) = usize::try_from(index).ok().and_then(|i| table.get(i)) else {
        return Value::Null;
    };
    if depth > 12 {
        return Value::Null;
    }
    let child = |v: &Value| expand(table, v.as_i64().unwrap_or(-1), depth + 1);
    match item {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, value) in map {
                let name = key
                    .strip_prefix('_')
                    .and_then(|k| k.parse::<usize>().ok())
                    .and_then(|k| table.get(k))
                    .and_then(Value::as_str);
                if let Some(name) = name {
                    out.insert(name.to_string(), child(value));
                }
            }
            Value::Object(out)
        }
        Value::Array(list) => Value::Array(list.iter().map(child).collect()),
        other => other.clone(),
    }
}

/// The `data` object of one route.
pub fn route_data(body: &str, route: &str) -> Result<Value> {
    let table: Vec<Value> = serde_json::from_str(body)?;
    let mut root = expand(&table, 0, 0);
    root.get_mut(route)
        .and_then(|r| r.get_mut("data"))
        .map(Value::take)
        .ok_or_else(|| anyhow!("route {route} missing in answer"))
}
