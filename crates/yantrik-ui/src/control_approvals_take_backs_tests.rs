//! #1554: the shell reads which take-backs an app publishes from its own `describe`, over its socket.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use super::published_detail_full_in;
use yantrik_ipc_transport::make_list::backed_by;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("yantrik-approvals-takebacks-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A socket answering every request with `describe`.
fn serve(path: &Path, describe: serde_json::Value) {
    let listener = std::os::unix::net::UnixListener::bind(path).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let asked: serde_json::Value = serde_json::from_str(&line).unwrap();
            let reply = serde_json::json!({ "jsonrpc": "2.0", "id": asked["id"], "result": describe });
            let mut stream = stream;
            let _ = stream.write_all(format!("{reply}\n").as_bytes());
        }
    });
}

fn notes(take_backs: Option<serde_json::Value>) -> serde_json::Value {
    let mut describe = serde_json::json!({
        "app": "notes", "summary": "Notes", "state": {},
        "actions": [{ "name": "new_note", "description": "Create a note", "permission": "standard",
                      "parameters": { "type": "object", "properties": { "title": { "type": "string" } }, "required": [] } }],
    });
    if let Some(names) = take_backs {
        describe["take_backs"] = names;
    }
    describe
}

fn read(tag: &str, describe: serde_json::Value) -> (Vec<String>, bool) {
    let dir = scratch(tag);
    serve(&dir.join("app-notes.sock"), describe);
    let installed = crate::surfaces::shipped_catalogue();
    let (_, _, published) = published_detail_full_in(&dir, &installed, "notes", "new_note", &serde_json::json!({ "title": "x" })).expect("described");
    let backed = backed_by("notes", "new_note", &published.take_backs);
    (published.take_backs, backed)
}

#[test]
fn the_shell_reads_the_take_backs_an_app_publishes_and_an_app_publishing_none_is_not_backed() {
    let (published, backed) = read("with", notes(Some(serde_json::json!(["take_back_note"]))));
    assert_eq!(published, ["take_back_note"]);
    assert!(backed, "the app publishes the take-back for new_note");

    let (published, backed) = read("without", notes(None));
    assert!(published.is_empty() && !backed, "no `take_backs` in describe: fails closed");

    let (published, backed) = read("other", notes(Some(serde_json::json!(["take_back_event"]))));
    assert_eq!(published, ["take_back_event"]);
    assert!(!backed, "another make's take-back does not back this one");
}
