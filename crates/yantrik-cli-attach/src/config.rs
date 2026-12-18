//! The config writers: add the `yos` and `yantrikdb` MCP servers to an agent's own config, and
//! take exactly those back out.
//!
//! # What they touch
//!
//! Only the MCP section (`[mcp_servers]` in Codex's TOML, `mcpServers` in Claude Code's and
//! Gemini's JSON). The rest of the file is carried through. Nothing is printed or logged, and an
//! [`Error`] never holds a byte of the file: a parser's message can quote the text it choked on,
//! and `~/.claude.json` is a file a token could be in. The agent's credentials live in other files
//! (`auth.json`, `.credentials.json`, `oauth_creds.json`), which this module has no path to.
//!
//! # The marker
//!
//! Every entry written carries `env.YANTRIK_ATTACHED_BY = "yantrik-os"`. [`remove`] deletes an
//! entry only when it carries it, so a `yos` the person added by hand is never ours to remove,
//! and [`add`] never overwrites one (it says [`Added::Kept`]). Adding again replaces our own entry
//! with the current one: idempotent, never two.
//!
//! # A broken file
//!
//! A file that does not parse is left byte-for-byte as it was, and the answer is an error. Before
//! the first change, what is about to be replaced is kept as `<file>.yantrik-backup` (0600, the
//! first one only): the previous `yos` and `yantrikdb` entries and nothing else. The rest of the
//! file, which may hold an OAuth field or a key, is never copied. The new file is written to an
//! exclusive 0600 temporary file beside the old one and renamed over it, so a file is never
//! partly written and never readable by anyone it was not before.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::agent::Agent;

pub const MARKER_KEY: &str = "YANTRIK_ATTACHED_BY";
pub const MARKER_VALUE: &str = "yantrik-os";
/// The variable the bridge reads the path of its identity file from. A path is not a secret.
pub const TOKEN_FILE_ENV: &str = "YANTRIK_AGENT_TOKEN_FILE";
pub const YOS: &str = "yos";
pub const YANTRIKDB: &str = "yantrikdb";
/// An act can wait on a card for minutes; the agent's own default would cut the wait short.
pub const TOOL_TIMEOUT_SECS: u64 = 300;

/// What is registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Servers {
    pub yos_command: String,
    pub yantrikdb_command: String,
    pub yantrikdb_args: Vec<String>,
    /// Where this agent's `yos-mcp` finds its identity.
    pub token_file: PathBuf,
}

impl Servers {
    /// The installed locations, and the database the person's other harnesses use.
    pub fn standard(db: &str, token_file: PathBuf) -> Servers {
        Servers {
            yos_command: "/opt/yantrik/bin/yos-mcp".into(),
            yantrikdb_command: "/opt/yantrik/bin/yantrik-mcp".into(),
            yantrikdb_args: vec!["--db".into(), db.into()],
            token_file,
        }
    }
}

/// Why a file was not changed. Sentences only, with no file content in them.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unreadable(String),
    /// The file is there and is not what its format says. Left as it was.
    Broken(String),
    /// The MCP section is there and is not a table. Left as it was.
    Shape(String),
    Write(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unreadable(p) => write!(f, "{p} could not be read, so nothing was changed."),
            Error::Broken(p) => write!(f, "{p} is not valid, so it was left exactly as it was."),
            Error::Shape(p) => write!(
                f,
                "The MCP section of {p} is not a table, so it was left exactly as it was."
            ),
            Error::Write(p) => write!(f, "{p} could not be written; it is as it was."),
        }
    }
}

impl std::error::Error for Error {}

/// What happened to one server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    New,
    /// Ours from an earlier press, replaced with the current entry.
    Refreshed,
    /// The person's own entry of that name: left alone.
    Kept,
}

fn entry(servers: &Servers, name: &str, json_timeout_ms: bool) -> Value {
    let mut env = Map::new();
    env.insert(MARKER_KEY.into(), json!(MARKER_VALUE));
    let mut e = Map::new();
    match name {
        YOS => {
            env.insert(
                TOKEN_FILE_ENV.into(),
                json!(servers.token_file.to_string_lossy()),
            );
            e.insert("command".into(), json!(servers.yos_command));
            e.insert("args".into(), json!([]));
            if json_timeout_ms {
                e.insert("timeout".into(), json!(TOOL_TIMEOUT_SECS * 1000));
            }
        }
        _ => {
            e.insert("command".into(), json!(servers.yantrikdb_command));
            e.insert("args".into(), json!(servers.yantrikdb_args));
        }
    }
    e.insert("env".into(), Value::Object(env));
    Value::Object(e)
}

fn is_ours(v: &Value) -> bool {
    v.get("env")
        .and_then(|e| e.get(MARKER_KEY))
        .and_then(Value::as_str)
        == Some(MARKER_VALUE)
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

fn read(path: &Path) -> Result<Option<String>, Error> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Error::Unreadable(shown(path))),
    }
}

/// Register `yos` and `yantrikdb` in `agent`'s config under `home`.
pub fn add(
    agent: Agent,
    home: &Path,
    servers: &Servers,
) -> Result<Vec<(&'static str, Added)>, Error> {
    let path = agent.config_file(home);
    let text = read(&path)?;
    let (new_text, done, before) = if agent.is_toml() {
        add_toml(text.as_deref().unwrap_or(""), servers, &path)?
    } else {
        add_json(text.as_deref().unwrap_or(""), servers, &path)?
    };
    if done.iter().any(|(_, a)| *a != Added::Kept) {
        write(&path, Some(&before), &new_text)?;
    }
    Ok(done)
}

/// Remove what [`add`] wrote, and only that. Returns the names removed.
pub fn remove(agent: Agent, home: &Path) -> Result<Vec<&'static str>, Error> {
    let path = agent.config_file(home);
    let Some(text) = read(&path)? else {
        return Ok(vec![]);
    };
    let (new_text, gone) = if agent.is_toml() {
        remove_toml(&text, &path)?
    } else {
        remove_json(&text, &path)?
    };
    if !gone.is_empty() {
        write(&path, None, &new_text)?;
    }
    Ok(gone)
}

/// The servers of ours that the person already has in their own hand-written entries: names that
/// [`add`] would leave alone (`Added::Kept`). Reads only the MCP section, changes nothing.
pub fn held_by_hand(agent: Agent, home: &Path) -> Result<Vec<&'static str>, Error> {
    let path = agent.config_file(home);
    let Some(text) = read(&path)? else {
        return Ok(vec![]);
    };
    let mut out = vec![];
    if agent.is_toml() {
        let doc: toml_edit::DocumentMut = text.parse().map_err(|_| Error::Broken(shown(&path)))?;
        if let Some(section) = doc.get("mcp_servers") {
            let Some(t) = section.as_table_like() else {
                return Err(Error::Shape(shown(&path)));
            };
            for n in [YOS, YANTRIKDB] {
                if t.get(n).is_some_and(|v| !toml_is_ours(v)) {
                    out.push(n);
                }
            }
        }
    } else {
        let v: Value = serde_json::from_str(&text).map_err(|_| Error::Broken(shown(&path)))?;
        if let Some(section) = v.get("mcpServers") {
            let Some(t) = section.as_object() else {
                return Err(Error::Shape(shown(&path)));
            };
            for n in [YOS, YANTRIKDB] {
                if t.get(n).is_some_and(|e| !is_ours(e)) {
                    out.push(n);
                }
            }
        }
    }
    Ok(out)
}

/// Whether both servers are registered by us.
pub fn is_attached(agent: Agent, home: &Path) -> bool {
    let Ok(Some(text)) = read(&agent.config_file(home)) else {
        return false;
    };
    let names = if agent.is_toml() {
        text.parse::<toml_edit::DocumentMut>().ok().map(|d| {
            [YOS, YANTRIKDB].map(|n| {
                d.get("mcp_servers")
                    .and_then(|t| t.get(n))
                    .and_then(|e| e.get("env"))
                    .and_then(|e| e.get(MARKER_KEY))
                    .and_then(|v| v.as_str())
                    == Some(MARKER_VALUE)
            })
        })
    } else {
        serde_json::from_str::<Value>(&text).ok().map(|v| {
            [YOS, YANTRIKDB].map(|n| {
                v.get("mcpServers")
                    .and_then(|m| m.get(n))
                    .is_some_and(is_ours)
            })
        })
    };
    names.is_some_and(|n| n.iter().all(|x| *x))
}

type Added3 = (String, Vec<(&'static str, Added)>, Value);

fn add_json(text: &str, servers: &Servers, path: &Path) -> Result<Added3, Error> {
    let mut root: Value = if text.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(text).map_err(|_| Error::Broken(shown(path)))?
    };
    let Some(obj) = root.as_object_mut() else {
        return Err(Error::Broken(shown(path)));
    };
    let section = obj.entry("mcpServers").or_insert_with(|| json!({}));
    let Some(table) = section.as_object_mut() else {
        return Err(Error::Shape(shown(path)));
    };
    let mut done = vec![];
    let mut before = Map::new();
    for name in [YOS, YANTRIKDB] {
        let how = match table.get(name) {
            Some(v) if !is_ours(v) => Added::Kept,
            Some(_) => Added::Refreshed,
            None => Added::New,
        };
        if how != Added::Kept {
            before.insert(name.into(), table.get(name).cloned().unwrap_or(Value::Null));
            table.insert(name.into(), entry(servers, name, true));
        }
        done.push((name, how));
    }
    let mut out = serde_json::to_string_pretty(&root).map_err(|_| Error::Write(shown(path)))?;
    out.push('\n');
    Ok((out, done, Value::Object(before)))
}

fn remove_json(text: &str, path: &Path) -> Result<(String, Vec<&'static str>), Error> {
    let mut root: Value = serde_json::from_str(text).map_err(|_| Error::Broken(shown(path)))?;
    let Some(obj) = root.as_object_mut() else {
        return Err(Error::Broken(shown(path)));
    };
    let mut gone = vec![];
    if let Some(section) = obj.get_mut("mcpServers") {
        let Some(table) = section.as_object_mut() else {
            return Err(Error::Shape(shown(path)));
        };
        for name in [YOS, YANTRIKDB] {
            if table.get(name).is_some_and(is_ours) {
                table.remove(name);
                gone.push(name);
            }
        }
        if table.is_empty() && !gone.is_empty() {
            obj.remove("mcpServers");
        }
    }
    let mut out = serde_json::to_string_pretty(&root).map_err(|_| Error::Write(shown(path)))?;
    out.push('\n');
    Ok((out, gone))
}

fn toml_entry(servers: &Servers, name: &str) -> toml_edit::Table {
    use toml_edit::{value, Array, Table};
    let mut t = Table::new();
    let (command, args): (&str, Vec<String>) = match name {
        YOS => (&servers.yos_command, vec![]),
        _ => (&servers.yantrikdb_command, servers.yantrikdb_args.clone()),
    };
    t["command"] = value(command);
    let mut a = Array::new();
    for x in args {
        a.push(x);
    }
    t["args"] = value(a);
    if name == YOS {
        t["tool_timeout_sec"] = value(TOOL_TIMEOUT_SECS as i64);
    }
    let mut env = toml_edit::InlineTable::new();
    env.insert(MARKER_KEY, MARKER_VALUE.into());
    if name == YOS {
        env.insert(
            TOKEN_FILE_ENV,
            servers.token_file.to_string_lossy().as_ref().into(),
        );
    }
    t["env"] = value(env);
    t
}

fn toml_is_ours(item: &toml_edit::Item) -> bool {
    item.get("env")
        .and_then(|e| e.get(MARKER_KEY))
        .and_then(|v| v.as_str())
        == Some(MARKER_VALUE)
}

fn add_toml(text: &str, servers: &Servers, path: &Path) -> Result<Added3, Error> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|_| Error::Broken(shown(path)))?;
    if doc.get("mcp_servers").is_none() {
        let mut t = toml_edit::Table::new();
        t.set_implicit(true);
        doc["mcp_servers"] = toml_edit::Item::Table(t);
    }
    let Some(table) = doc["mcp_servers"].as_table_mut() else {
        return Err(Error::Shape(shown(path)));
    };
    let mut done = vec![];
    let mut before = Map::new();
    for name in [YOS, YANTRIKDB] {
        let how = match table.get(name) {
            Some(v) if !toml_is_ours(v) => Added::Kept,
            Some(_) => Added::Refreshed,
            None => Added::New,
        };
        if how != Added::Kept {
            before.insert(
                name.into(),
                table
                    .get(name)
                    .map(|i| json!(i.to_string()))
                    .unwrap_or(Value::Null),
            );
            table.insert(name, toml_edit::Item::Table(toml_entry(servers, name)));
        }
        done.push((name, how));
    }
    Ok((doc.to_string(), done, Value::Object(before)))
}

fn remove_toml(text: &str, path: &Path) -> Result<(String, Vec<&'static str>), Error> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|_| Error::Broken(shown(path)))?;
    let mut gone = vec![];
    if let Some(section) = doc.get_mut("mcp_servers") {
        let Some(table) = section.as_table_like_mut() else {
            return Err(Error::Shape(shown(path)));
        };
        for name in [YOS, YANTRIKDB] {
            if table.get(name).is_some_and(toml_is_ours) {
                table.remove(name);
                gone.push(name);
            }
        }
        if table.is_empty() && !gone.is_empty() {
            doc.remove("mcp_servers");
        }
    }
    Ok((doc.to_string(), gone))
}

/// Keep what is about to be replaced (the first time only), then replace the file atomically, with
/// the mode it had. `before` is the MCP entries being replaced, never the file.
fn write(path: &Path, before: Option<&Value>, after: &str) -> Result<(), Error> {
    let fail = || Error::Write(shown(path));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|_| fail())?;
    }
    if let Some(entries) = before {
        let backup = PathBuf::from(format!("{}.yantrik-backup", path.display()));
        if !backup.exists() {
            let note = json!({
                "what": "The MCP entries the desktop replaced when it gave this agent its tools. Nothing else of the file is kept here.",
                "file": path.display().to_string(),
                "entries": entries,
            });
            let text = serde_json::to_string_pretty(&note).map_err(|_| fail())?;
            write_atomic(&backup, &text, None).map_err(|_| fail())?;
        }
    }
    let mode = existing_mode(path);
    write_atomic(path, after, mode).map_err(|_| fail())
}

#[cfg(unix)]
fn existing_mode(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .ok()
        .map(|m| m.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn existing_mode(_: &Path) -> Option<u32> {
    None
}

/// Write `text` to `path` as a 0600 file the person alone can read, atomically.
pub(crate) fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    write_atomic(path, text, None)
}

/// An exclusive temporary file beside `path` (`create_new`, mode 0600 from its first byte, a
/// random name so nobody can plant it), synced, set to `mode` (0600 when `None`), then renamed
/// over `path`. A file that already existed never has its content under a wider mode than it had,
/// and a failure leaves the old file as it was and no temporary file behind.
fn write_atomic(path: &Path, text: &str, mode: Option<u32>) -> std::io::Result<()> {
    let mut salt = [0u8; 8];
    getrandom::getrandom(&mut salt)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    let suffix: String = salt.iter().map(|b| format!("{b:02x}")).collect();
    let tmp = PathBuf::from(format!("{}.yantrik-tmp-{suffix}", path.display()));
    let attempt = (|| -> std::io::Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(mode.unwrap_or(0o600)))?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if attempt.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    attempt?;
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("yantrik-cli-attach-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn servers(home: &Path) -> Servers {
        Servers::standard(
            "/home/p/.yantrik/memory.db",
            home.join(".x/yantrik-agent-token"),
        )
    }

    fn put(agent: Agent, home: &Path, text: &str) -> PathBuf {
        let p = agent.config_file(home);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        p
    }

    const PERSONS: [(Agent, &str); 3] = [
        (
            Agent::Codex,
            "model = \"gpt-5\"\n# my note\n[mcp_servers.mine]\ncommand = \"mine\"\n",
        ),
        (
            Agent::Claude,
            r#"{"numStartups": 3, "mcpServers": {"mine": {"command": "mine"}}}"#,
        ),
        (
            Agent::Gemini,
            r#"{"theme": "dark", "mcpServers": {"mine": {"command": "mine"}}}"#,
        ),
    ];

    #[test]
    fn add_registers_both_servers_and_keeps_the_rest() {
        for (agent, text) in PERSONS {
            let h = home(&format!("add-{}", agent.id()));
            let p = put(agent, &h, text);
            let done = add(agent, &h, &servers(&h)).unwrap();
            assert_eq!(done, vec![(YOS, Added::New), (YANTRIKDB, Added::New)]);
            let after = fs::read_to_string(&p).unwrap();
            assert!(
                after.contains("mine")
                    && after.contains("yos-mcp")
                    && after.contains("yantrik-mcp"),
                "{after}"
            );
            assert!(is_attached(agent, &h));
            if agent.is_toml() {
                assert!(
                    after.contains("# my note") && after.contains("tool_timeout_sec = 300"),
                    "{after}"
                );
            } else {
                assert!(after.contains("numStartups") || after.contains("theme"));
            }
            assert!(
                PathBuf::from(format!("{}.yantrik-backup", p.display())).exists(),
                "backed up"
            );
            assert!(
                !fs::read_dir(p.parent().unwrap())
                    .unwrap()
                    .flatten()
                    .any(|f| f.file_name().to_string_lossy().contains("yantrik-tmp")),
                "no temporary file left"
            );
        }
    }

    #[test]
    fn adding_again_is_idempotent() {
        for (agent, text) in PERSONS {
            let h = home(&format!("again-{}", agent.id()));
            let p = put(agent, &h, text);
            add(agent, &h, &servers(&h)).unwrap();
            let once = fs::read_to_string(&p).unwrap();
            let done = add(agent, &h, &servers(&h)).unwrap();
            assert_eq!(
                done,
                vec![(YOS, Added::Refreshed), (YANTRIKDB, Added::Refreshed)]
            );
            assert_eq!(fs::read_to_string(&p).unwrap(), once, "{agent:?}");
            // The backup is still the first press's (nothing of ours was there before).
            let backup: Value = serde_json::from_str(
                &fs::read_to_string(format!("{}.yantrik-backup", p.display())).unwrap(),
            )
            .unwrap();
            assert!(
                backup["entries"]["yos"].is_null() && backup["entries"]["yantrikdb"].is_null(),
                "{backup}"
            );
        }
    }

    #[test]
    fn take_back_removes_only_what_was_ours() {
        for (agent, text) in PERSONS {
            let h = home(&format!("back-{}", agent.id()));
            let p = put(agent, &h, text);
            add(agent, &h, &servers(&h)).unwrap();
            let gone = remove(agent, &h).unwrap();
            assert_eq!(gone, vec![YOS, YANTRIKDB]);
            let after = fs::read_to_string(&p).unwrap();
            assert!(
                after.contains("mine")
                    && !after.contains("yos-mcp")
                    && !after.contains("yantrik-mcp"),
                "{after}"
            );
            assert!(!is_attached(agent, &h));
            assert!(
                remove(agent, &h).unwrap().is_empty(),
                "a second Take back finds nothing"
            );
        }
    }

    #[test]
    fn a_server_the_person_added_by_hand_is_never_overwritten_or_removed() {
        let h = home("hand");
        let p = put(
            Agent::Codex,
            &h,
            "[mcp_servers.yos]\ncommand = \"/usr/local/bin/my-yos\"\n[mcp_servers.yantrikdb]\ncommand = \"db\"\n",
        );
        let before = fs::read_to_string(&p).unwrap();
        let done = add(Agent::Codex, &h, &servers(&h)).unwrap();
        assert_eq!(done, vec![(YOS, Added::Kept), (YANTRIKDB, Added::Kept)]);
        assert_eq!(fs::read_to_string(&p).unwrap(), before);
        assert!(remove(Agent::Codex, &h).unwrap().is_empty());
        assert_eq!(fs::read_to_string(&p).unwrap(), before);
    }

    #[test]
    fn a_broken_file_is_left_untouched_with_an_error_that_quotes_nothing() {
        for (agent, junk) in [
            (Agent::Codex, "model = \"secret-value\n[[["),
            (Agent::Claude, "{\"oauth\": \"secret-value\" ,,"),
            (Agent::Gemini, "not json secret-value"),
        ] {
            let h = home(&format!("broken-{}", agent.id()));
            let p = put(agent, &h, junk);
            let err = add(agent, &h, &servers(&h)).unwrap_err();
            assert!(matches!(err, Error::Broken(_)));
            assert!(!err.to_string().contains("secret-value"));
            assert_eq!(fs::read_to_string(&p).unwrap(), junk);
            assert!(remove(agent, &h).is_err());
            assert_eq!(fs::read_to_string(&p).unwrap(), junk);
            assert!(!PathBuf::from(format!("{}.yantrik-backup", p.display())).exists());
        }
    }

    #[test]
    fn a_missing_file_is_made_and_taken_back_to_an_empty_section() {
        let h = home("missing");
        add(Agent::Gemini, &h, &servers(&h)).unwrap();
        assert!(is_attached(Agent::Gemini, &h));
        remove(Agent::Gemini, &h).unwrap();
        let v: Value =
            serde_json::from_str(&fs::read_to_string(Agent::Gemini.config_file(&h)).unwrap())
                .unwrap();
        assert!(v.get("mcpServers").is_none());
    }

    #[test]
    fn the_credentials_files_are_never_opened() {
        let h = home("creds");
        let dir = Agent::Codex.dir(&h);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("auth.json"), "SECRET").unwrap();
        add(Agent::Codex, &h, &servers(&h)).unwrap();
        remove(Agent::Codex, &h).unwrap();
        assert_eq!(fs::read_to_string(dir.join("auth.json")).unwrap(), "SECRET");
        for f in fs::read_dir(&dir).unwrap().flatten() {
            if f.file_name() != "auth.json" {
                assert!(
                    !fs::read_to_string(f.path()).unwrap().contains("SECRET"),
                    "{:?}",
                    f.path()
                );
            }
        }
    }

    #[test]
    fn the_backup_holds_the_replaced_entries_and_nothing_of_the_rest_of_the_file() {
        let secret = "SYNTHETIC-OAUTH-CREDENTIAL-1234";
        for (agent, text) in [
            (Agent::Codex, format!("oauth_token = \"{secret}\"\n[mcp_servers.other]\ncommand = \"o\"\nenv = {{ KEY = \"{secret}\" }}\n")),
            (Agent::Claude, format!(r#"{{"oauthAccount": {{"accessToken": "{secret}"}}, "mcpServers": {{"other": {{"env": {{"K": "{secret}"}}}}}}}}"#)),
            (Agent::Gemini, format!(r#"{{"oauth": "{secret}"}}"#)),
        ] {
            let h = home(&format!("bk-{}", agent.id()));
            let p = put(agent, &h, &text);
            add(agent, &h, &servers(&h)).unwrap();
            let backup = fs::read_to_string(format!("{}.yantrik-backup", p.display())).unwrap();
            assert!(!backup.contains(secret), "{agent:?}: {backup}");
            assert!(!backup.contains("other"), "an unrelated server is not copied either");
            // The file itself keeps everything the person had.
            assert!(fs::read_to_string(&p).unwrap().contains(secret));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_keeps_its_mode_and_a_new_one_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let h = home("modes");
        let p = put(Agent::Gemini, &h, "{}");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        add(Agent::Gemini, &h, &servers(&h)).unwrap();
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o640
        );
        let h = home("modes-new");
        add(Agent::Gemini, &h, &servers(&h)).unwrap();
        assert_eq!(
            fs::metadata(Agent::Gemini.config_file(&h))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        // A file the person had at 0644 is not tightened under them, and one at 0600 is not widened.
        let h = home("modes-600");
        let p = put(Agent::Claude, &h, "{}");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        add(Agent::Claude, &h, &servers(&h)).unwrap();
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn held_by_hand_names_what_the_person_added_themselves() {
        let h = home("held");
        put(
            Agent::Codex,
            &h,
            "[mcp_servers.yos]\ncommand = \"/usr/local/bin/my-yos\"\n",
        );
        assert_eq!(held_by_hand(Agent::Codex, &h).unwrap(), vec![YOS]);
        let h = home("held-none");
        assert!(held_by_hand(Agent::Claude, &h).unwrap().is_empty());
        add(Agent::Claude, &h, &servers(&h)).unwrap();
        assert!(
            held_by_hand(Agent::Claude, &h).unwrap().is_empty(),
            "ours is not by hand"
        );
    }
}
