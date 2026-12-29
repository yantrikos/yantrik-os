//! A search or a page read that was allowed and then failed (#2049): the person reads the shell's own sentence. Only for the web's two
//! tools, and only for the shell's fixed beginnings below, taken from its source; every other refusal is said as `assistant_words`
//! says it, whatever words the app or the page used.

/// The most the person reads of it, in characters.
const MOST: usize = 200;

/// How the shell begins every answer of a request that was sent and brought nothing (`web_send::send`, `Gates::failed`).
pub(crate) const SEARCH_FAILED: &str = "The search could not run";
pub(crate) const PAGE_FAILED: &str = "The page could not be read";

/// The bridge's fixed line in front of an error that an action answered with (`yos-mcp`, `app_said_no`).
const BRIDGE_LINE: &str = "the app answered with an error";

/// Whether the call is the web's own: the tool by its name (with or without an MCP prefix), or `os_act` with the shell's act.
fn is_web_call(name: &str, target: &str) -> bool {
    let (name, target) = (name.trim().to_ascii_lowercase(), target.trim().to_ascii_lowercase());
    let web = |id: &str| matches!(id, "web_search" | "web_fetch");
    if target.is_empty() {
        return web(name.rsplit("__").next().unwrap_or(""));
    }
    matches!(target.as_str(), "shell.web_search" | "shell.web_fetch")
}

/// The shell's sentence of a web action that failed, as the person reads it; `None` for anything else.
pub(crate) fn failed_step(reason: &str, name: &str, target: &str) -> Option<String> {
    if !is_web_call(name, target) || !reason.to_ascii_lowercase().contains(BRIDGE_LINE) {
        return None;
    }
    let (_, said) = reason.split_once("refused:")?;
    let said = said.trim();
    let said = said.strip_prefix("Error:").unwrap_or(said).trim_start();
    let begins = |start: &str| said.strip_prefix(start).is_some_and(|rest| rest.starts_with(':'));
    if begins(PAGE_FAILED) {
        // What follows may hold the site's address or its server's answer: that is for the mind, and in the step's details.
        return Some(format!("{PAGE_FAILED}."));
    }
    // What follows here is the shell's own: which search did not answer, and how.
    begins(SEARCH_FAILED).then(|| first_sentence(said))
}

/// The first sentence only, as plain words: control, hidden and direction signs dropped, quote signs made plain, no brackets from the
/// machine, bounded.
fn first_sentence(text: &str) -> String {
    let kept: String = text
        .chars()
        .filter(|c| !c.is_control() || c.is_whitespace())
        .filter(|c| !yantrik_invisible::is_invisible(*c))
        .map(|c| if matches!(c, '"' | '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{201f}' | '\u{ab}' | '\u{bb}' | '\u{2033}' | '\u{3003}' | '\u{ff02}') { '\'' } else { c })
        .collect();
    let one_line = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let sentence = one_line.split(" (").next().unwrap_or("");
    let sentence = sentence.split(". ").next().unwrap_or("").trim_end_matches('.');
    let mut chars = sentence.chars();
    let mut said: String = chars.next().into_iter().flat_map(char::to_uppercase).collect::<String>() + chars.as_str();
    if said.chars().count() > MOST - 1 {
        said = said.chars().take(MOST - 1).collect::<String>().trim_end().to_string() + "\u{2026}";
    } else {
        said.push('.');
    }
    said
}
