//! `say "<sentence>"...`: each sentence read by `yantrik-say` and done on this desktop, over the apps'
//! own sockets, with the time it took. For trying the crate on a machine before the shell uses it; it
//! has no model, opens no network connection and sends nothing anywhere.
//!
//! `--dry` says what would be done and does nothing.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use chrono::{Days, Local, NaiveDate, NaiveDateTime, NaiveTime};
use serde_json::{json, Value};
use yantrik_say::{answer, day_words, Answer, Event, World};

fn call(app: &str, method: &str, params: Value) -> Result<Value, String> {
    let dir = std::env::var("XDG_RUNTIME_DIR").map_err(|_| "no XDG_RUNTIME_DIR")?;
    let mut s = UnixStream::connect(format!("{dir}/yantrik/app-{app}.sock")).map_err(|e| format!("{app}: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(15))).ok();
    let line = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string() + "\n";
    s.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let mut back = String::new();
    BufReader::new(s).read_line(&mut back).map_err(|e| e.to_string())?;
    let reply: Value = serde_json::from_str(&back).map_err(|e| e.to_string())?;
    match reply.get("error") {
        Some(e) if !e.is_null() => Err(e["message"].as_str().unwrap_or("refused").to_string()),
        _ => Ok(reply["result"].clone()),
    }
}

fn act(app: &str, action: &str, args: Value) -> Result<Value, String> {
    call(app, "app.act", json!({ "action": action, "args": args }))
}

struct Machine {
    shell: RefCell<Option<Value>>,
}

impl Machine {
    fn shell(&self) -> Option<Value> {
        if self.shell.borrow().is_none() {
            *self.shell.borrow_mut() = call("shell", "app.describe", json!({})).ok().map(|d| d["state"].clone());
        }
        self.shell.borrow().clone()
    }
}

impl World for Machine {
    fn now(&self) -> NaiveDateTime {
        Local::now().naive_local()
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        let names = ["Notes", "Calendar", "Email", "Files", "Terminal", "Editor", "Browser", "Weather", "Settings"];
        Some(names.iter().map(|n| (n.to_lowercase(), n.to_string())).collect())
    }
    fn notes(&self) -> Option<Vec<String>> {
        let d = call("notes", "app.describe", json!({})).ok()?;
        // `describe` lists the first hundred: past that it is not the whole library.
        if d["state"]["notes"].as_array()?.len() >= 100 {
            return library();
        }
        let live = |n: &&Value| !n["trash"].as_bool().unwrap_or(false);
        Some(d["state"]["notes"].as_array()?.iter().filter(live).filter_map(|n| n["title"].as_str().map(String::from)).collect())
    }
    fn note_text(&self, title: &str) -> Option<String> {
        act("notes", "open_note", json!({ "title": title })).ok()?;
        call("notes", "app.describe", json!({})).ok()?["state"]["content"].as_str().map(String::from)
    }
    fn events(&self) -> Option<Vec<Event>> {
        let today = self.now().date();
        let to = today.checked_add_days(Days::new(60))?;
        let r = act("calendar", "events_between", json!({ "from": today.to_string(), "to": to.to_string() })).ok()?;
        // One entry that cannot be read, and the calendar is not known: never a shorter list.
        let mut days: Vec<String> = Vec::new();
        for e in r["result"]["events"].as_array()? {
            let day = e["date"].as_str()?.to_string();
            if !days.contains(&day) {
                days.push(day);
            }
        }
        // `events_between` gives no ids; a day's own list does. (The shell reads the calendar service.)
        let mut all = Vec::new();
        for day in days {
            act("calendar", "show_date", json!({ "date": day })).ok()?;
            let d = call("calendar", "app.describe", json!({})).ok()?;
            for e in d["state"]["events_on_selected_day"].as_array()? {
                all.push(event(e)?);
            }
        }
        Some(all)
    }
    fn volume(&self) -> Option<i64> {
        self.shell()?["audio"]["volume"].as_i64()
    }
}

fn event(e: &Value) -> Option<Event> {
    let all_day = e["all_day"].as_bool()?;
    let time = if all_day { None } else { Some(NaiveTime::parse_from_str(e["time"].as_str()?.get(..5)?, "%H:%M").ok()?) };
    Some(Event {
        id: e["id"].as_str()?.to_string(),
        title: e["title"].as_str()?.to_string(),
        date: NaiveDate::parse_from_str(e["date"].as_str()?, "%Y-%m-%d").ok()?,
        time,
        until: NaiveDate::parse_from_str(e["date"].as_str()?, "%Y-%m-%d").ok()?,
        end: None,
        shared_or_repeats: ["attendees", "recurrence"].iter().any(|k| !matches!(&e[*k], Value::Null) && e[*k] != json!([])),
    })
}

/// Every note's title, from the library's own files: the first heading, as Notes names it.
fn library() -> Option<Vec<String>> {
    let home = std::env::var("SAY_HOME").or_else(|_| std::env::var("HOME")).ok()?;
    let mut titles = Vec::new();
    for f in std::fs::read_dir(format!("{home}/.local/share/yantrik/notes")).ok()? {
        let path = f.ok()?.path();
        if path.extension().is_some_and(|x| x == "md") {
            let text = std::fs::read_to_string(path).ok()?;
            titles.push(text.lines().find(|l| !l.trim().is_empty())?.trim_start_matches('#').trim().to_string());
        }
    }
    Some(titles)
}

fn main() {
    let mut said: Vec<String> = std::env::args().skip(1).collect();
    let dry = said.first().is_some_and(|a| a == "--dry");
    if dry {
        said.remove(0);
    }
    for sentence in said {
        let machine = Machine { shell: RefCell::new(None) };
        let start = Instant::now();
        let got = answer(&sentence, &machine);
        let read = start.elapsed();
        let reply = match got {
            Answer::NotMine => "(for the mind)".to_string(),
            Answer::Ask(q) => q,
            Answer::Tell(text) => text,
            Answer::Confirm { shown, .. } => format!("would show first, and write only on Add: {shown}"),
            Answer::Day(day) => machine.events().map_or("(could not read the calendar)".into(), |e| day_words(day, machine.now(), &e, false).unwrap_or_else(|| "(the mind's)".into())),
            Answer::Do { steps, done, .. } if dry => format!("would do {steps:?} and say {done}"),
            Answer::Do { steps, done, .. } => {
                match steps.into_iter().try_for_each(|s| act(s.app, s.action, s.args).map(|_| ())) {
                    Ok(()) => done,
                    Err(why) => format!("Not done: {why}"),
                }
            }
        };
        println!("{:>5} ms ({:>3} to read)  {sentence}\n          {}", start.elapsed().as_millis(), read.as_millis(), reply.replace('\n', "\n          "));
    }
}
