//! What a chat read, kept for the voice: one record per read, with its kind and the turn it was read in (#2179). The marks of the chat
//! (`taint_scope::read`) are a set of names and stay as they are for cards, commands, sending and helpers; this is the voice's own
//! account beside them, so a read made again in a later turn is noticed, and what was decided when it happened is kept.

use crate::looked::is_screen_read;
use crate::marks::{kind_of, Kind, MEMORY_NOT_PLAIN};

/// One read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub name: String,
    pub kind: Kind,
    /// The turn it was read in, by the shell's count for that chat.
    pub turn: u64,
    /// The turn could not be told: it counts for that one and the next.
    pub loose: bool,
}

/// Why the whole chat is on the screen, for the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Mail,
    Password,
    Browser,
    /// A recalled note of which it is not known that it may be said.
    Note,
    Private,
}

impl Why {
    /// What the chat read, in words of ours: never a name that came from an app or a mind.
    fn read(self) -> &'static str {
        match self {
            Why::Mail => "read your mail",
            Why::Password => "seen your passwords",
            Why::Browser => "read a page in the browser",
            Why::Note => "read a note that may come from your mail or a page",
            Why::Private => "read something private",
        }
    }

    /// Said once per chat, in words of ours.
    pub fn notice(self) -> String {
        format!("This chat has {}, so I answer on the screen. In a new chat I can speak.", self.read())
    }

    /// The quiet line under an answer that was asked for aloud and not read.
    pub fn line(self) -> String {
        format!("This chat has {}, so answers stay on the screen. Start a new chat to hear them again.", self.read())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Clear,
    /// The answer of this turn stays on the screen.
    ThisAnswer,
    WholeChat(Why),
}

impl Heard {
    pub fn new(name: &str, kind: Kind, turn: u64, loose: bool) -> Heard {
        Heard { name: name.to_string(), kind, turn, loose }
    }

    /// As kept on disk: `<kind>|<turn>|<loose>|<name>`.
    pub fn encode(&self) -> String {
        let k = match self.kind {
            Kind::Said => 's',
            Kind::ThisAnswer => 't',
            Kind::WholeChat => 'w',
        };
        format!("{k}|{}|{}|{}", self.turn, u8::from(self.loose), self.name)
    }

    /// A record that cannot be read is of the third kind.
    pub fn decode(text: &str) -> Heard {
        let lost = || Heard::new("an unreadable record of what this chat read", Kind::WholeChat, 0, false);
        let mut parts = text.splitn(4, '|');
        let (Some(k), Some(turn), Some(loose), Some(name)) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return lost() };
        let kind = match k {
            "s" => Kind::Said,
            "t" => Kind::ThisAnswer,
            "w" => Kind::WholeChat,
            _ => return lost(),
        };
        let loose = match loose {
            "0" => false,
            "1" => true,
            _ => return lost(),
        };
        match turn.parse() {
            Ok(turn) => Heard { name: name.to_string(), kind, turn, loose },
            Err(_) => lost(),
        }
    }
}

/// A read is made. Said reads are not kept; a read of the whole chat once per name; a read of this answer once per name and turn, and
/// the ones older than the turn before are let go.
pub fn record(list: &mut Vec<Heard>, read: Heard, kept: usize) {
    match read.kind {
        Kind::Said => {}
        Kind::WholeChat => {
            if list.iter().filter(|h| h.kind == Kind::WholeChat).count() < kept && !list.iter().any(|h| h.kind == Kind::WholeChat && h.name == read.name) {
                list.push(read);
            }
        }
        Kind::ThisAnswer => {
            list.retain(|h| h.kind == Kind::WholeChat || h.turn.saturating_add(1) >= read.turn);
            if !list.iter().any(|h| h.kind == Kind::ThisAnswer && h.name == read.name && h.turn == read.turn) {
                list.push(read);
            }
        }
    }
}

/// An old chat, whose marks say no more than a name: the third kind for the names of the third kind and for a describe or a read of the
/// screen that names no app (`os_describe`, `os_perception`, `os_screen`); the other reads of this answer, counting for the turn that is
/// running and the next. Said names are not kept.
pub fn legacy<S: AsRef<str>>(names: &[S], turn: u64) -> Vec<Heard> {
    let mut list = Vec::new();
    for name in names.iter().map(AsRef::as_ref) {
        let lower = name.trim().to_ascii_lowercase();
        let screen_of_a_window = is_screen_read(&lower) && !matches!(lower.as_str(), "os_perception" | "os_screen");
        let kind = if screen_of_a_window { Kind::ThisAnswer } else { kind_of(name) };
        record(&mut list, Heard::new(name, kind, turn, kind == Kind::ThisAnswer), usize::MAX / 2);
    }
    list
}

fn why_of(heard: &[Heard]) -> Why {
    let whole = || heard.iter().filter(|h| h.kind == Kind::WholeChat).map(|h| h.name.trim().to_ascii_lowercase());
    if whole().any(|n| n.starts_with("email") || n.starts_with("mail") || n == "inbox") {
        Why::Mail
    } else if whole().any(|n| n.starts_with("vault") || n.contains("password")) {
        Why::Password
    } else if whole().any(|n| n.starts_with("browser")) {
        Why::Browser
    } else if whole().next().is_some() && whole().all(|n| n == MEMORY_NOT_PLAIN) {
        Why::Note
    } else {
        Why::Private
    }
}

/// What the chat's reads decide for the answer of `turn`. `full` is the shell's word that the list of marks it keeps is full: what came
/// after the last one kept is not known.
pub fn verdict(heard: &[Heard], turn: u64, full: bool) -> Verdict {
    if full || heard.iter().any(|h| h.kind == Kind::WholeChat) {
        return Verdict::WholeChat(why_of(heard));
    }
    let counts = |h: &Heard| h.kind == Kind::ThisAnswer && (h.turn == turn || (h.loose && h.turn.saturating_add(1) == turn));
    if heard.iter().any(counts) { Verdict::ThisAnswer } else { Verdict::Clear }
}

/// Records loaded from disk after the desktop was started again: the turn count begins again, so what a read of this answer holds is of no turn
/// that can be told (turn 0, loose: it counts for the running turn and the next). A read of the whole chat is kept as it is.
pub fn after_restart(list: &[Heard]) -> Vec<Heard> {
    list.iter().map(|h| if h.kind == Kind::ThisAnswer { Heard::new(&h.name, h.kind, 0, true) } else { h.clone() }).collect()
}
