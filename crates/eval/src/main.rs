//! `leyes-eval SERVER DATA QUESTIONS.jsonl [--misses] [--also WORDINGS.jsonl]`: accuracy by class,
//! latency and memory, measured from outside. The wordings are what a model adds to each question.

mod client;
mod grade;

use std::collections::BTreeMap;
use std::error::Error;
use std::time::{Duration, Instant};

use client::Client;
use serde_json::{json, Value};

#[derive(Default)]
struct Tally {
    asked: u32,
    first: u32,
    five: u32,
}

fn percentile(sorted: &[Duration], share: f64) -> f64 {
    let at = ((sorted.len() as f64 - 1.0) * share).round() as usize;
    sorted.get(at).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [server, data, questions, rest @ ..] = args.as_slice() else {
        return Err("usage: leyes-eval SERVER DATA QUESTIONS.jsonl [--misses] [--also WORDINGS.jsonl]".into());
    };
    let misses = rest.iter().any(|a| a == "--misses");
    let cases: Vec<Value> =
        std::fs::read_to_string(questions)?.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;

    let also: BTreeMap<String, Value> = match rest.iter().position(|a| a == "--also").and_then(|i| rest.get(i + 1)) {
        None => BTreeMap::new(),
        Some(path) => std::fs::read_to_string(path)?
            .lines()
            .map(serde_json::from_str::<Value>)
            .map(|line| line.map(|l| (l["id"].as_str().unwrap_or_default().to_string(), l["also"].clone())))
            .collect::<Result<_, _>>()?,
    };
    let ask = |case: &Value| {
        let mut arguments = json!({"query": case["query"], "limit": 5});
        if let Some(said) = case["id"].as_str().and_then(|id| also.get(id)) {
            arguments["also"] = said.clone();
        }
        arguments
    };

    let started = Instant::now();
    let mut client = Client::start(server, data)?;
    client.call("search_law", json!({"query": "arrendamiento"}))?;
    let first_answer = started.elapsed();
    let at_rest = client.resident();

    let mut tallies: BTreeMap<&str, Tally> = BTreeMap::new();
    let mut repealed = (0, 0);
    let mut waits = Vec::new();
    for case in &cases {
        let class = case["class"].as_str().unwrap_or("?");
        let query = case["query"].as_str().ok_or("a question has no query")?;
        let expected = grade::targets(case, "expected");
        let acceptable = grade::targets(case, "acceptable");
        let (found, waited) = client.call("search_law", ask(case))?;
        waits.push(waited);
        let at = match class {
            "citation" | "trap" => {
                let (read, _) = client.call("read_law", json!({"citation": query}))?;
                let right = if class == "trap" { grade::refused(&read) } else { grade::read_right(&read, &[expected.clone(), acceptable.clone()].concat()) };
                right.then_some(1)
            }
            // The question is which norm replaced it: finding only the replaced one is not an answer.
            "currency" => {
                repealed.1 += u32::from(!acceptable.is_empty());
                repealed.0 += u32::from(grade::shown_repealed(&found, &acceptable));
                grade::position(&found, &expected)
            }
            _ => grade::position(&found, &[expected.clone(), acceptable].concat()),
        };
        let tally = tallies.entry(class).or_default();
        tally.asked += 1;
        tally.first += u32::from(at == Some(1));
        tally.five += u32::from(at.is_some());
        if misses && at.is_none() {
            let got: Vec<&str> =
                found["results"].as_array().into_iter().flatten().filter_map(|r| r["citation"].as_str()).collect();
            println!("MISS {class} «{query}» want {expected:?} got {got:?}");
        }
    }

    for (class, t) in &tallies {
        println!("{class:<13} {:>3} asked  first {:>3}  in five {:>3}  ({:.0} %)", t.asked, t.first, t.five,
            f64::from(t.five) * 100.0 / f64::from(t.asked.max(1)));
    }
    println!("replaced norm shown as repealed: {} of {}", repealed.0, repealed.1);
    // Asked again in the same order, with the pages of the file already in memory.
    let mut warm = Vec::new();
    for _ in 0..5 {
        for case in &cases {
            warm.push(client.call("search_law", ask(case))?.1);
        }
    }
    warm.sort_unstable();
    waits.sort_unstable();
    println!("search, first pass: p50 {:.2} ms, p99 {:.2} ms", percentile(&waits, 0.5), percentile(&waits, 0.99));
    println!("search, warm:       p50 {:.2} ms, p99 {:.2} ms", percentile(&warm, 0.5), percentile(&warm, 0.99));
    println!("start to first answer: {:.0} ms", first_answer.as_secs_f64() * 1000.0);
    println!("resident: {:?} KiB after one search, {:?} KiB at the end", at_rest, client.resident());
    Ok(())
}
