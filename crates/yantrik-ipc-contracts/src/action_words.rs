//! The sentences an action's description carries for the gate to read (open-ended, always asks,
//! leaves the machine, fetches an address). Moved out of `control_surface` unchanged (#1576), which re-exports them.

/// The sentence that makes an action open-ended: what it runs is whatever it was given, so it
/// can do anything the person can. [`Action::open_ended`] appends it to the description, and
/// `yantrik_ipc_transport::gate::open_ended` looks for it, so the reader of the description is
/// told exactly what the gate enforces — the shape `gate::unrecoverable` already reads, with one
/// sentence instead of seven phrases, because this is a declaration and not a guess at prose.
///
/// What it means at the gate (Pranab's decision of 29 September 2026): above `safe` it asks in
/// `ask`, `auto` and plain bypass, and a session rule DOES cover it — a mind asks once per
/// session to run commands, not once per command. Full bypass runs it unasked; plan refuses it.
pub const OPEN_ENDED: &str = "What it runs can do anything you can.";

/// The sentence that makes an action the person's to allow, every time: it is asked about in
/// every mode but full bypass (which asks nothing, #1357), and no session rule or standing rule answers for it
/// (#1124, H1). [`Action::always_asks`] appends it, `gate::decide` refuses a call that carries no
/// grant (full bypass runs it, audited), and the shell's `request_approval` raises the card whatever its table says: the way
/// the taint already forces a card in every mode, with a declaration in place of a conversation's
/// record. For what widens what a Mind may do on its own afterwards (a workshop grant), where an
/// answer given once must not stand for the next one.
pub const ALWAYS_ASKS: &str = "The person allows each one on a card, in every mode.";

/// Does `purpose` declare [`ALWAYS_ASKS`]? Case aside, as the gate reads its other sentences.
pub fn always_asks(purpose: &str) -> bool {
    purpose.to_lowercase().contains(&ALWAYS_ASKS.to_lowercase())
}

/// The sentence that makes an action a way off the machine for free text: what it is given may
/// leave this machine (a report, a prompt to a hosted model, a message). [`Action::leaves_machine`]
/// appends it. The MCP bridge reads it (`yos-mcp`): from a conversation that has read the person's
/// private state, such an action asks in every mode but full bypass, which asks nothing and records it.
pub const LEAVES_MACHINE: &str = "What it is given may leave this machine.";

/// Does `purpose` declare [`LEAVES_MACHINE`]? Case aside, as the gate reads its other sentences.
pub fn leaves_machine(purpose: &str) -> bool {
    purpose.to_lowercase().contains(&LEAVES_MACHINE.to_lowercase())
}

/// The sentence that names the parameter holding an address the action fetches, said as
/// `It fetches the address in `url`.` ([`Action::fetches_address`]). From a tainted conversation
/// such an action is visited-or-ask like the browser's `go`, with the address shown whole.
pub fn fetches_address_sentence(param: &str) -> String {
    format!("It fetches the address in `{param}`.")
}

/// The parameter [`fetches_address_sentence`] names in `purpose`, if it says so.
pub fn fetches_address(purpose: &str) -> Option<String> {
    let at = purpose.find("It fetches the address in `")? + "It fetches the address in `".len();
    let name = &purpose[at..];
    let name = &name[..name.find("`.")?];
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then(|| name.to_string())
}

/// Parameter names that hold an address to fetch. An action that takes one must declare it with
/// [`Action::fetches_address`]; publishing its schema in a debug build (every test) panics if it
/// does not, so a new app cannot quietly add a way to send data to an address.
pub const ADDRESS_PARAMS: [&str; 7] = ["url", "uri", "link", "href", "webhook", "endpoint", "address"];

/// `description` with `sentence` said at its end, once.
pub(crate) fn with_sentence(description: &str, sentence: &str) -> String {
    if description.contains(sentence) {
        return description.to_string();
    }
    let said = description.trim_end();
    if said.is_empty() {
        return sentence.to_string();
    }
    let stop = if said.ends_with(['.', '!', '?']) { "" } else { "." };
    format!("{said}{stop} {sentence}")
}
