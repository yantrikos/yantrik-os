//! The requests the shared loop really makes (`harnesses/lib/plain_loop.py`, captured by `scripts/capture_loop_requests.py`), played
//! through the translation against the strict stand-in. A long filler in a fixture is stored as `{{FILL:n}}`.

use serde_json::{json, Value};

use super::stand_in::*;
use super::Kept;

const FILL: &str = "lorem ipsum dolor sit amet ";

pub(crate) fn fixture(name: &str) -> Vec<Value> {
    let raw = match name {
        "handed_file" => include_str!("fixtures/handed_file.json"),
        "sixteen_results" => include_str!("fixtures/sixteen_results.json"),
        "twelve_turns" => include_str!("fixtures/twelve_turns.json"),
        "web_go_midway" => include_str!("fixtures/web_go_midway.json"),
        other => panic!("no fixture {other}"),
    };
    let mut text = raw.to_string();
    while let Some(at) = text.find("{{FILL:") {
        let end = at + text[at..].find("}}").unwrap() + 2;
        let n: usize = text[at + 7..end - 2].parse().unwrap();
        text.replace_range(at..end, &FILL.repeat(n / FILL.len() + 1)[..n]);
    }
    serde_json::from_str(&text).unwrap()
}

fn ids(request: &Value) -> Vec<String> {
    request["messages"].as_array().unwrap().iter().flat_map(|m| m["tool_calls"].as_array().into_iter().flatten()).filter_map(|c| c["id"].as_str().map(str::to_string)).collect()
}

/// What the model said to request `i`: thinking and the calls the next request shows, or words.
fn answer(requests: &[Value], i: usize) -> Say {
    let before = ids(&requests[i]);
    let calls: Vec<Value> = requests.get(i + 1).map(|n| n["messages"].as_array().unwrap().iter().flat_map(|m| m["tool_calls"].as_array().into_iter().flatten()).filter(|c| !before.contains(&c["id"].as_str().unwrap().to_string())).cloned().collect()).unwrap_or_default();
    let mut p = start(40, 0, 0);
    if calls.is_empty() {
        p.extend(text_block(0, "Done.").into_iter().flatten());
        p.extend(end("end_turn", 3).into_iter().flatten());
    } else {
        p.extend(thinking_block(0, &format!("thought {i}"), &format!("SIG{i}")).into_iter().flatten());
        for (n, c) in calls.iter().enumerate() {
            p.extend(tool_block(n as u64 + 1, c["id"].as_str().unwrap(), c["function"]["name"].as_str().unwrap(), &[c["function"]["arguments"].as_str().unwrap()]).into_iter().flatten());
        }
        p.extend(end("tool_use", 20).into_iter().flatten());
    }
    Say::Events(vec![p])
}

/// Every request of a fixture, in order, through the translation to `stand`; the answers are what the next request shows.
pub(crate) fn script(requests: &[Value]) -> Vec<Say> {
    (0..requests.len()).map(|i| answer(requests, i)).collect()
}

/// `(status, the answer's text)` of each request, for `model`.
pub(crate) fn play(stand: &StandIn, kept: &Kept, requests: &[Value], model: &str) -> Vec<(u16, String)> {
    requests
        .iter()
        .map(|r| {
            let mut body = r.clone();
            body["model"] = json!(model);
            let reply = call(stand, kept, body);
            (reply.status, text_of(reply))
        })
        .collect()
}
