//! `harness.detail`: a harness correcting the line the picker shows under its name.
//!
//! A mind's detail ("Hermes 0.9 · qwen3.8:27b") is announced at attach, but what it names can change
//! while the mind stays attached: the person picks another model. A re-attach would replace the
//! entry and fail the turns it owes, so this changes the one line and nothing else. It is held to
//! the same rules as the attach (the caller must hold the session; an address loses its sign-in).

use super::{Host, Peer};

/// The most characters of a mind's detail that are ever kept.
const DETAIL_CHARS: usize = 120;

/// A mind's detail as it may be drawn, for the attach and for `harness.detail` alike (one rule, so
/// the two cannot differ): on one line (control, newline and bidi characters become spaces; the
/// zero-width ones go), an address without its sign-in, at most [`DETAIL_CHARS`] characters.
/// `None` when nothing is left to show.
pub fn shown_detail(raw: &str) -> Option<String> {
    // Bound the work first: a harness can send a megabyte.
    let bounded: String = raw.chars().take(DETAIL_CHARS * 8).filter(|c| !is_invisible(*c)).collect();
    let spaced: String = bounded.chars().map(|c| if c.is_control() || is_bidi(c) { ' ' } else { c }).collect();
    let line = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown = yantrik_shown_address::without_sign_in(&line);
    let mut kept: String = shown.chars().take(DETAIL_CHARS).collect();
    if shown.chars().count() > DETAIL_CHARS {
        kept.pop();
        kept.push('\u{2026}');
    }
    Some(kept).filter(|d| !d.trim().is_empty())
}

/// Unicode's bidirectional formatting characters: marks, embeddings, overrides and isolates (the
/// host is transport-free, so it cannot borrow `yantrik-ipc-transport`'s list of them).
fn is_bidi(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Format characters that draw nothing (zero-width spaces and joiners, the word joiner, a BOM).
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}')
}

/// What the shell makes of a mind's detail before it is listed: `(mind id, the name it is listed
/// under, what it announced)`, the line to show instead (`None`: show what it announced).
type ModelLine = Box<dyn Fn(&str, &str, Option<&str>) -> Option<String> + Send + Sync>;

static MODEL_LINE: std::sync::RwLock<Option<ModelLine>> = std::sync::RwLock::new(None);

/// How long a derived line is kept before the shell is asked again. `list()` is called from many
/// places that only look up a name, some of them on the UI thread; the answer reads files and the
/// call log. A change the shell knows of ([`refresh_model_lines`]) does not wait for this.
const LINE_TTL: std::time::Duration = std::time::Duration::from_secs(1);

/// `(mind id, name, announced detail)` -> when it was asked, and what the shell said. An announced
/// detail or a name that changed is a different key, so a re-attach is never answered from before.
type LineKey = (String, String, Option<String>);
type Lines = std::collections::HashMap<LineKey, (std::time::Instant, Option<String>)>;
static LINES: std::sync::Mutex<Option<Lines>> = std::sync::Mutex::new(None);

/// The shell says which model a mind's detail line names. The shell routes the mind's calls, so it
/// knows the model before the mind does: after a restart, before the mind's next turn, and after
/// a pick changes. The mind's own detail still says the rest ("Hermes 0.14.0"). One per process,
/// like the one host.
pub fn set_model_line(line: impl Fn(&str, &str, Option<&str>) -> Option<String> + Send + Sync + 'static) {
    *MODEL_LINE.write().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(line));
    refresh_model_lines();
}

/// Forget the lines derived so far: the pick, an account or the consent changed, so the next
/// listing asks the shell again.
pub fn refresh_model_lines() {
    *LINES.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The shell's line for one mind, from the cache while it is fresh. The cache's lock is never held
/// while the shell is asked.
fn derived(hook: &ModelLine, row: &crate::Entry) -> Option<String> {
    let key: LineKey = (row.id.clone(), row.name.clone(), row.detail.clone());
    let cached = LINES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&key)).filter(|(at, _)| at.elapsed() < LINE_TTL).map(|(_, line)| line.clone());
    if let Some(line) = cached {
        return line;
    }
    let line = hook(&row.id, &row.name, row.detail.as_deref()).and_then(|l| shown_detail(&l));
    let mut lines = LINES.lock().unwrap_or_else(|e| e.into_inner());
    let map = lines.get_or_insert_with(Default::default);
    map.retain(|_, (at, _)| at.elapsed() < LINE_TTL);
    map.insert(key, (std::time::Instant::now(), line.clone()));
    line
}

/// `rows` with the shell's model line on each attached mind's detail. Takes the guard so that the
/// state's lock is let go before the shell is asked: its answer reads files and logs and must not
/// be able to wait on the host.
pub(super) fn displayed(state: std::sync::MutexGuard<'_, super::State>, mut rows: Vec<crate::Entry>) -> Vec<crate::Entry> {
    drop(state);
    let hook = MODEL_LINE.read().unwrap_or_else(|e| e.into_inner());
    if let Some(hook) = hook.as_ref() {
        for row in rows.iter_mut().filter(|r| !r.builtin) {
            if let Some(shown) = derived(hook, row) {
                row.detail = Some(shown);
            }
        }
    }
    rows
}

impl Host {
    /// The name a mind is listed under, read from the registry alone. Unlike [`Host::list`] it
    /// never asks the shell for a detail line, so the shell may call it while it is working out
    /// that line (a pick that is gone names its mind in the sentence it says) without asking
    /// itself the same question again.
    pub fn name_of(&self, id: &str) -> Option<String> {
        let mut state = self.lock();
        self.reap(&mut state);
        match self.builtins.iter().find(|h| h.id() == id) {
            Some(h) => Some(h.name().to_string()),
            None => state.attached.get(id).map(|a| a.announced.name.clone()),
        }
    }

    /// What an attached mind itself announced as its detail (at attach, or by `harness.detail`),
    /// read from the registry alone: never the line the shell shows in its place in
    /// [`Host::list`]. For a rule that must read what the mind sent (#1915); a face shows
    /// `list()`'s. `None` for a built-in, an unknown id, or a mind that sent nothing.
    pub fn announced_detail(&self, id: &str) -> Option<String> {
        let mut state = self.lock();
        self.reap(&mut state);
        state.attached.get(id).and_then(|a| a.announced.detail.clone())
    }

    /// `harness.detail`.
    pub(super) fn set_detail(&self, params: &serde_json::Value, peer: Peer) -> Result<serde_json::Value, String> {
        let detail = params["detail"].as_str().ok_or("`detail` is missing; it is the text to show under the name")?;
        let mut state = self.lock();
        let harness = Self::touch(&mut state.attached, params, peer, &*self.descends)?;
        harness.announced.detail = shown_detail(detail);
        Ok(serde_json::json!({}))
    }
}

#[cfg(test)]
mod tests {
    use crate::{host::Host, protocol};

    #[test]
    fn a_harness_can_change_its_detail_without_attaching_again() {
        let host = Host::new(Vec::new());
        let attached = host.handle(protocol::ATTACH, &serde_json::json!({ "id": "hermes", "name": "Hermes", "detail": "Hermes 1 \u{b7} picked" })).unwrap();
        let session = attached["session"].as_str().unwrap().to_string();
        host.handle(protocol::DETAIL, &serde_json::json!({ "session": session, "detail": "Hermes 1 \u{b7} qwen3.8:27b" })).unwrap();
        let row = host.list().into_iter().find(|e| e.id == "hermes").unwrap();
        assert_eq!(row.detail.as_deref(), Some("Hermes 1 \u{b7} qwen3.8:27b"));
    }

    /// The hook is one per process; tests that set it take turns.
    static HOOK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// #1162: the shell's model line replaces what a mind announced, at once, with no turn and no
    /// re-attach; a mind it says nothing of keeps its own words. The hook is global, so this mind has an id no other test uses.
    #[test]
    fn the_shells_model_line_is_what_a_listed_detail_says() {
        let _turn = HOOK.lock().unwrap_or_else(|e| e.into_inner());
        let host = Host::new(Vec::new());
        host.handle(protocol::ATTACH, &serde_json::json!({ "id": "shelled-1162", "name": "Hermes", "detail": "Hermes 0.14.0" })).unwrap();
        host.handle(protocol::ATTACH, &serde_json::json!({ "id": "pi", "name": "Pi", "detail": "Pi 1" })).unwrap();
        super::set_model_line(|id, _name, announced| (id == "shelled-1162").then(|| format!("{} \u{b7} qwen3.8:27b", announced.unwrap_or("Hermes").split(" \u{b7} ").next().unwrap())));
        let said = |id: &str| host.list().into_iter().find(|e| e.id == id).unwrap().detail;
        assert_eq!(said("shelled-1162").as_deref(), Some("Hermes 0.14.0 \u{b7} qwen3.8:27b"));
        assert_eq!(said("pi").as_deref(), Some("Pi 1"));
        *super::MODEL_LINE.write().unwrap() = None;
    }

    /// #1915: the Mind announces "yantrik-gateway:picked"; the listing says "Yantrik Mind · qwen3.8:27b"
    /// in its place. A rule that must read what the Mind sent (is it still on the gateway?) reads
    /// it by `announced_detail`, which the shell's line never touches.
    #[test]
    fn what_a_mind_announced_is_read_apart_from_the_line_the_listing_shows() {
        let _turn = HOOK.lock().unwrap_or_else(|e| e.into_inner());
        let host = Host::new(Vec::new());
        let attached = host.handle(protocol::ATTACH, &serde_json::json!({ "id": "mind-1915", "name": "Yantrik Mind", "detail": "yantrik-gateway:picked" })).unwrap();
        super::set_model_line(|id, name, _| (id == "mind-1915").then(|| format!("{name} \u{b7} qwen3.8:27b")));
        let listed = host.list().into_iter().find(|e| e.id == "mind-1915").unwrap().detail;
        assert_eq!(listed.as_deref(), Some("Yantrik Mind \u{b7} qwen3.8:27b"), "the listing shows the shell's line");
        assert_eq!(host.announced_detail("mind-1915").as_deref(), Some("yantrik-gateway:picked"), "the words it sent");
        let session = attached["session"].as_str().unwrap().to_string();
        host.handle(protocol::DETAIL, &serde_json::json!({ "session": session, "detail": "ollama-cloud:deepseek-v4.1-flash" })).unwrap();
        assert_eq!(host.announced_detail("mind-1915").as_deref(), Some("ollama-cloud:deepseek-v4.1-flash"), "a correction is what it sent now");
        assert_eq!(host.announced_detail("nobody-1915"), None);
        *super::MODEL_LINE.write().unwrap() = None;
    }

    /// #1162, the crash: the shell names a mind inside its own line hook (a gone pick says whose
    /// pick it is). Reading the name must not ask the hook again: that was the recursion that
    /// overflowed the shell's stack.
    #[test]
    fn a_minds_name_is_read_without_asking_the_shell_for_its_line() {
        let _turn = HOOK.lock().unwrap_or_else(|e| e.into_inner());
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = asked.clone();
        super::set_model_line(move |id, _, _| {
            if id == "named-1162" {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            None
        });
        let host = Host::new(Vec::new());
        host.handle(protocol::ATTACH, &serde_json::json!({ "id": "named-1162", "name": "Hermes Agent", "detail": "Hermes 1" })).unwrap();
        assert_eq!(host.name_of("named-1162").as_deref(), Some("Hermes Agent"));
        assert_eq!(host.name_of("nobody-1162"), None);
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0, "a name is not a listing");
        host.list();
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1, "a listing still asks");
        *super::MODEL_LINE.write().unwrap() = None;
    }

    /// #1162 L4: listing is called from many places that only look a name up. The shell is asked
    /// once for a mind while its line is fresh, again when the announced detail changes, and again
    /// at once when the shell says something changed.
    #[test]
    fn the_shell_is_not_asked_again_for_every_listing() {
        let _turn = HOOK.lock().unwrap_or_else(|e| e.into_inner());
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = asked.clone();
        super::set_model_line(move |id, _, _| {
            if id == "cached-1162" {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            (id == "cached-1162").then(|| "Hermes \u{b7} m".to_string())
        });
        let host = Host::new(Vec::new());
        let attached = host.handle(protocol::ATTACH, &serde_json::json!({ "id": "cached-1162", "name": "Hermes", "detail": "Hermes 1" })).unwrap();
        let asks = || asked.load(std::sync::atomic::Ordering::SeqCst);
        for _ in 0..20 {
            host.list();
        }
        assert_eq!(asks(), 1, "twenty listings, one question");
        super::refresh_model_lines();
        host.list();
        assert_eq!(asks(), 2, "a change the shell knows of is asked about at once");
        let session = attached["session"].as_str().unwrap();
        host.handle(protocol::DETAIL, &serde_json::json!({ "session": session, "detail": "Hermes 2" })).unwrap();
        host.list();
        assert_eq!(asks(), 3, "a new announced detail is a new question");
        *super::MODEL_LINE.write().unwrap() = None;
    }

    fn list_detail(host: &Host) -> Option<String> {
        host.list().into_iter().find(|e| e.id == "hermes").unwrap().detail
    }

    /// L1 of #1162: the attach and `harness.detail` share one rule, and each is tested against it.
    fn hostile() -> Vec<(String, &'static str)> {
        vec![
            ("Hermes 1 \u{b7} \u{202E}gpj.4o-tpg\nUndo: possible\r\t\u{200B}".to_string(), "Hermes 1 \u{b7} gpj.4o-tpg Undo: possible"),
            ("x".repeat(1_000_000), "capped"),
            ("qwen \u{b7} https://user:sk-secret@aig.example/v1".to_string(), "no sign-in"),
        ]
    }

    fn check(shown: &str, kind: &str) {
        assert!(!shown.chars().any(|c| c.is_control() || super::is_bidi(c) || super::is_invisible(c)), "{shown:?}");
        assert!(shown.chars().count() <= super::DETAIL_CHARS, "{} chars", shown.chars().count());
        assert!(!shown.contains("sk-secret"), "{shown}");
        if kind != "capped" && kind != "no sign-in" {
            assert_eq!(shown, kind);
        }
    }

    #[test]
    fn a_detail_sent_by_harness_detail_is_one_short_plain_line() {
        for (raw, kind) in hostile() {
            let host = Host::new(Vec::new());
            let attached = host.handle(protocol::ATTACH, &serde_json::json!({ "id": "hermes", "name": "Hermes", "detail": "a" })).unwrap();
            let session = attached["session"].as_str().unwrap().to_string();
            host.handle(protocol::DETAIL, &serde_json::json!({ "session": session, "detail": raw })).unwrap();
            check(&list_detail(&host).unwrap(), kind);
        }
    }

    #[test]
    fn a_detail_sent_at_attach_is_held_to_the_same_rule() {
        for (raw, kind) in hostile() {
            let host = Host::new(Vec::new());
            host.handle(protocol::ATTACH, &serde_json::json!({ "id": "hermes", "name": "Hermes", "detail": raw })).unwrap();
            check(&list_detail(&host).unwrap(), kind);
        }
    }

    #[test]
    fn a_detail_with_nothing_to_show_is_none() {
        assert_eq!(super::shown_detail(" \u{200B}\n"), None);
    }

    #[test]
    fn a_stranger_cannot_change_a_detail() {
        let host = Host::new(Vec::new());
        host.handle(protocol::ATTACH, &serde_json::json!({ "id": "hermes", "name": "Hermes", "detail": "a" })).unwrap();
        assert!(host.handle(protocol::DETAIL, &serde_json::json!({ "session": "nope", "detail": "b" })).is_err());
        assert_eq!(host.list().into_iter().find(|e| e.id == "hermes").unwrap().detail.as_deref(), Some("a"));
    }
}
