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
//! the first change a copy is kept as `<file>.yantrik-backup` (0600, the first one only, so it is
//! the file as the person had it); the new file is written beside the old and renamed over it.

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
            Error::Shape(p) => write!(f, "The MCP section of {p} is not a table, so it was left exactly as it was."),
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
            env.insert(TOKEN_FILE_ENV.into(), json!(servers.token_file.to_string_lossy()));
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
    v.get("env").and_then(|e| e.get(MARKER_KEY)).and_then(Value::as_str) == Some(MARKER_VALUE)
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
pub fn add(agent: Agent, home: &Path, servers: &Servers) -> Result<Vec<(&'static str, Added)>, Error> {
    let path = agent.config_file(home);
    let text = read(&path)?;
    let before = text.as_deref().unwrap_or("");
    let (new_text, done) = if agent.is_toml() { add_toml(before, servers, &path)? } else { add_json(before, servers, &path)? };
    if done.iter().any(|(_, a)| *a != Added::Kept) {
        let section = mcp_section(agent, before);
        write(&path, text.is_some().then_some(section.as_str()), &new_text)?;
    }
    Ok(done)
}

/// What [`add`] would do, changing nothing: so a conflict is reported before an identity exists.
pub fn plan(agent: Agent, home: &Path, servers: &Servers) -> Result<Vec<(&'static str, Added)>, Error> {
    let path = agent.config_file(home);
    let text = read(&path)?;
    let before = text.as_deref().unwrap_or("");
    let done = if agent.is_toml() { add_toml(before, servers, &path)?.1 } else { add_json(before, servers, &path)?.1 };
    Ok(done)
}

/// Only the MCP section as it was, for the backup. The rest of the file (an OAuth field, any other
/// key) is never copied: undoing our change needs nothing but this.
fn mcp_section(agent: Agent, text: &str) -> String {
    if agent.is_toml() {
        let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else { return String::new() };
        match doc.get("mcp_servers") {
            Some(item) => {
                let mut one = toml_edit::DocumentMut::new();
                one["mcp_servers"] = item.clone();
                one.to_string()
            }
            None => String::new(),
        }
    } else {
        let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let section = v.get("mcpServers").cloned().unwrap_or(Value::Null);
        serde_json::to_string_pretty(&json!({ "mcpServers": section })).unwrap_or_default() + "\n"
    }
}

/// Remove what [`add`] wrote, and only that. Returns the names removed.
pub fn remove(agent: Agent, home: &Path) -> Result<Vec<&'static str>, Error> {
    let path = agent.config_file(home);
    let Some(text) = read(&path)? else { return Ok(vec![]) };
    let (new_text, gone) = if agent.is_toml() { remove_toml(&text, &path)? } else { remove_json(&text, &path)? };
    if !gone.is_empty() {
        write(&path, Some(&text), &new_text)?;
    }
    Ok(gone)
}

/// Whether both servers are registered by us.
pub fn is_attached(agent: Agent, home: &Path) -> bool {
    let Ok(Some(text)) = read(&agent.config_file(home)) else { return false };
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
            [YOS, YANTRIKDB].map(|n| v.get("mcpServers").and_then(|m| m.get(n)).is_some_and(is_ours))
        })
    };
    names.is_some_and(|n| n.iter().all(|x| *x))
}

fn add_json(text: &str, servers: &Servers, path: &Path) -> Result<(String, Vec<(&'static str, Added)>), Error> {
    let mut root: Value = if text.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(text).map_err(|_| Error::Broken(shown(path)))?
    };
    let Some(obj) = root.as_object_mut() else { return Err(Error::Broken(shown(path))) };
    let section = obj.entry("mcpServers").or_insert_with(|| json!({}));
    let Some(table) = section.as_object_mut() else { return Err(Error::Shape(shown(path))) };
    let mut done = vec![];
    for name in [YOS, YANTRIKDB] {
        let how = match table.get(name) {
            Some(v) if !is_ours(v) => Added::Kept,
            Some(_) => Added::Refreshed,
            None => Added::New,
        };
        if how != Added::Kept {
            table.insert(name.into(), entry(servers, name, true));
        }
        done.push((name, how));
    }
    let mut out = serde_json::to_string_pretty(&root).map_err(|_| Error::Write(shown(path)))?;
    out.push('\n');
    Ok((out, done))
}

fn remove_json(text: &str, path: &Path) -> Result<(String, Vec<&'static str>), Error> {
    let mut root: Value = serde_json::from_str(text).map_err(|_| Error::Broken(shown(path)))?;
    let Some(obj) = root.as_object_mut() else { return Err(Error::Broken(shown(path))) };
    let mut gone = vec![];
    if let Some(section) = obj.get_mut("mcpServers") {
        let Some(table) = section.as_object_mut() else { return Err(Error::Shape(shown(path))) };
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
        env.insert(TOKEN_FILE_ENV, servers.token_file.to_string_lossy().as_ref().into());
    }
    t["env"] = value(env);
    t
}

fn toml_is_ours(item: &toml_edit::Item) -> bool {
    item.get("env").and_then(|e| e.get(MARKER_KEY)).and_then(|v| v.as_str()) == Some(MARKER_VALUE)
}

fn add_toml(text: &str, servers: &Servers, path: &Path) -> Result<(String, Vec<(&'static str, Added)>), Error> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|_| Error::Broken(shown(path)))?;
    if doc.get("mcp_servers").is_none() {
        let mut t = toml_edit::Table::new();
        t.set_implicit(true);
        doc["mcp_servers"] = toml_edit::Item::Table(t);
    }
    let Some(table) = doc["mcp_servers"].as_table_mut() else { return Err(Error::Shape(shown(path))) };
    let mut done = vec![];
    for name in [YOS, YANTRIKDB] {
        let how = match table.get(name) {
            Some(v) if !toml_is_ours(v) => Added::Kept,
            Some(_) => Added::Refreshed,
            None => Added::New,
        };
        if how != Added::Kept {
            table.insert(name, toml_edit::Item::Table(toml_entry(servers, name)));
        }
        done.push((name, how));
    }
    Ok((doc.to_string(), done))
}

fn remove_toml(text: &str, path: &Path) -> Result<(String, Vec<&'static str>), Error> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|_| Error::Broken(shown(path)))?;
    let mut gone = vec![];
    if let Some(section) = doc.get_mut("mcp_servers") {
        let Some(table) = section.as_table_like_mut() else { return Err(Error::Shape(shown(path))) };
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

/// Keep the first copy of the MCP section, then replace the file atomically with the mode it had.
fn write(path: &Path, backup_of: Option<&str>, after: &str) -> Result<(), Error> {
    let fail = || Error::Write(shown(path));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|_| fail())?;
    }
    if let Some(section) = backup_of {
        let backup = PathBuf::from(format!("{}.yantrik-backup", path.display()));
        if !backup.exists() {
            write_private(&backup, section).map_err(|_| fail())?;
        }
    }
    let tmp = tmp_beside(path);
    write_tmp_private(&tmp, after).map_err(|_| fail())?;
    #[cfg(unix)]
    if let Ok(meta) = fs::metadata(path) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(meta.permissions().mode() & 0o777));
    }
    fs::rename(&tmp, path).map_err(|_| {
        let _ = fs::remove_file(&tmp);
        fail()
    })
}

fn tmp_beside(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.yantrik-tmp-{}", path.display(), std::process::id()))
}

/// A new file, 0600 from its first byte, that must not already exist (no pre-made link or file).
fn write_tmp_private(tmp: &Path, text: &str) -> std::io::Result<()> {
    let _ = fs::remove_file(tmp);
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()
}

/// `path` replaced atomically by a 0600 file: written beside it exclusively, then renamed over it,
/// so an older file's looser mode never carries over.
pub(crate) fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = tmp_beside(path);
    write_tmp_private(&tmp, text)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("yantrik-cli-attach-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn servers(home: &Path) -> Servers {
        Servers::standard("/home/p/.yantrik/memory.db", home.join(".x/yantrik-agent-token"))
    }

    fn put(agent: Agent, home: &Path, text: &str) -> PathBuf {
        let p = agent.config_file(home);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        p
    }

    const PERSONS: [(Agent, &str); 3] = [
        (Agent::Codex, "model = \"gpt-5\"\n# my note\n[mcp_servers.mine]\ncommand = \"mine\"\n"),
        (Agent::Claude, r#"{"numStartups": 3, "mcpServers": {"mine": {"command": "mine"}}}"#),
        (Agent::Gemini, r#"{"theme": "dark", "mcpServers": {"mine": {"command": "mine"}}}"#),
    ];

    #[test]
    fn add_registers_both_servers_and_keeps_the_rest() {
        for (agent, text) in PERSONS {
            let h = home(&format!("add-{}", agent.id()));
            let p = put(agent, &h, text);
            let done = add(agent, &h, &servers(&h)).unwrap();
            assert_eq!(done, vec![(YOS, Added::New), (YANTRIKDB, Added::New)]);
            let after = fs::read_to_string(&p).unwrap();
            assert!(after.contains("mine") && after.contains("yos-mcp") && after.contains("yantrik-mcp"), "{after}");
            assert!(is_attached(agent, &h));
            if agent.is_toml() {
                assert!(after.contains("# my note") && after.contains("tool_timeout_sec = 300"), "{after}");
            } else {
                assert!(after.contains("numStartups") || after.contains("theme"));
            }
            assert!(PathBuf::from(format!("{}.yantrik-backup", p.display())).exists(), "backed up");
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
            assert_eq!(done, vec![(YOS, Added::Refreshed), (YANTRIKDB, Added::Refreshed)]);
            assert_eq!(fs::read_to_string(&p).unwrap(), once, "{agent:?}");
            // The backup is still the MCP section as the person had it, not the first press's.
            let backup = fs::read_to_string(format!("{}.yantrik-backup", p.display())).unwrap();
            assert!(backup.contains("mine") && !backup.contains("yos-mcp"), "{backup}");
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
            assert!(after.contains("mine") && !after.contains("yos-mcp") && !after.contains("yantrik-mcp"), "{after}");
            assert!(!is_attached(agent, &h));
            assert!(remove(agent, &h).unwrap().is_empty(), "a second Take back finds nothing");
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
        let v: Value = serde_json::from_str(&fs::read_to_string(Agent::Gemini.config_file(&h)).unwrap()).unwrap();
        assert!(v.get("mcpServers").is_none());
    }

    #[test]
    fn the_backup_holds_the_mcp_section_only() {
        for (agent, text) in [
            (Agent::Codex, "oauth_secret = \"SYNTH-CRED\"\n[mcp_servers.mine]\ncommand = \"mine\"\n"),
            (Agent::Claude, r#"{"oauthAccount": {"token": "SYNTH-CRED"}, "mcpServers": {"mine": {"command": "mine"}}}"#),
            (Agent::Gemini, r#"{"apiKey": "SYNTH-CRED", "mcpServers": {"mine": {"command": "mine"}}}"#),
        ] {
            let h = home(&format!("bk-{}", agent.id()));
            let p = put(agent, &h, text);
            add(agent, &h, &servers(&h)).unwrap();
            let backup = fs::read_to_string(format!("{}.yantrik-backup", p.display())).unwrap();
            assert!(backup.contains("mine") && !backup.contains("SYNTH-CRED"), "{agent:?}: {backup}");
            // The file itself still has it: only the copy is scoped.
            assert!(fs::read_to_string(&p).unwrap().contains("SYNTH-CRED"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_loose_file_leaves_a_private_one() {
        use std::os::unix::fs::PermissionsExt;
        let h = home("loose");
        let p = h.join("loose");
        fs::write(&p, "old").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&p, "new").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_to_string(&p).unwrap(), "new");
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
                assert!(!fs::read_to_string(f.path()).unwrap().contains("SECRET"), "{:?}", f.path());
            }
        }
    }
}
