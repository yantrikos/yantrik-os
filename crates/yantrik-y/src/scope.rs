//! What the bubble says it sees: the shell's `sees` word and the scope line (#1498).

/// What the shell read of the window for an ask (its reply's `scope`, else `sees`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sees {
    /// The shell has taken the ask and is still reading the window (`pending`): its scope comes
    /// with the turn's first progress, and until then nothing is claimed.
    Pending,
    /// The app's own state (`state`).
    State,
    /// The window's accessibility tree (`tree`, `tree_cut`); `secrets`: fields left out.
    Tree { cut: bool, secrets: bool },
    /// The person kept its contents on this computer (`kept_local`).
    KeptLocal,
    /// The card was not answered (`unanswered`).
    Unanswered,
    /// On the private list (`private`).
    Private,
    /// Private mode is on (`private_mode`).
    PrivateMode,
    /// Another account's window (`other_account`).
    OtherAccount,
    /// Not proved to be the window, or nothing in it to read (`not_proved`).
    NotProved,
    /// The title only (`title`, and anything the shell does not say).
    #[default]
    Title,
}

impl Sees {
    /// From the shell's word. Anything it does not know is the title: the claim that says less.
    pub fn of(word: &str) -> Sees {
        match word {
            "pending" => Sees::Pending,
            "state" => Sees::State,
            "tree" => Sees::Tree { cut: false, secrets: false },
            "tree_cut" => Sees::Tree { cut: true, secrets: false },
            "kept_local" => Sees::KeptLocal,
            "unanswered" => Sees::Unanswered,
            "private" => Sees::Private,
            "private_mode" => Sees::PrivateMode,
            "other_account" => Sees::OtherAccount,
            "not_proved" => Sees::NotProved,
            _ => Sees::Title,
        }
    }

    /// From the shell's reply: the finer `scope` when it is there, else `sees`, and the count of
    /// fields left out.
    pub fn from_reply(reply: &serde_json::Value) -> Sees {
        let word = reply["scope"].as_str().or(reply["sees"].as_str()).unwrap_or("");
        match Sees::of(word) {
            Sees::Tree { cut, .. } => Sees::Tree {
                cut,
                secrets: reply["secrets_left_out"].as_u64().unwrap_or(0) > 0,
            },
            other => other,
        }
    }
}

/// The line that says what the bubble sees. Always shown: the person is told what is looked at.
pub fn scope_line(app_name: &str, sees: Sees) -> String {
    match sees {
        Sees::Pending => format!("Looking at {app_name}'s window\u{2026}"),
        Sees::State => format!("Reading {app_name}'s own state · nothing else on your screen"),
        Sees::Tree { cut, secrets } => {
            let mut line = if cut {
                format!("Reading the first part of {app_name}'s window · it was too long to read whole")
            } else {
                format!("Reading {app_name}'s window, as it describes itself · nothing else on your screen")
            };
            if secrets {
                line.push_str(" · password fields left out");
            }
            line
        }
        Sees::KeptLocal => {
            format!("{app_name}'s title only · you kept its contents on this computer")
        }
        Sees::Unanswered => {
            format!("{app_name}'s title only · you didn't answer, so its contents stayed here")
        }
        Sees::Private => format!("{app_name}'s title only · it's on your private list"),
        Sees::PrivateMode => format!("{app_name}'s title only · Private mode is on"),
        Sees::OtherAccount => format!("{app_name}'s title only · it belongs to another account"),
        Sees::NotProved => format!("{app_name}'s title only · I couldn't read inside it"),
        Sees::Title => format!("{app_name}'s title only · I can't see inside it yet"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scope_line_says_what_was_read() {
        assert_eq!(
            scope_line("Calendar", Sees::State),
            "Reading Calendar's own state · nothing else on your screen"
        );
        assert_eq!(
            scope_line("Calendar", Sees::Title),
            "Calendar's title only · I can't see inside it yet"
        );
        assert_eq!(Sees::of("state"), Sees::State);
        assert_eq!(Sees::of("title"), Sees::Title);
        assert_eq!(Sees::of("picture"), Sees::Title);
        assert_eq!(
            Sees::of(""),
            Sees::Title,
            "before the shell says, the claim that says less"
        );
        for sees in [Sees::State, Sees::Title, Sees::KeptLocal, Sees::Private] {
            // The bubble is 300 px wide at 12 px: the line is one that elides, not wraps, and a
            // long app name is cut by the elide, so only the fixed part is held short.
            assert!(scope_line("", sees).chars().count() <= 60, "{sees:?}");
        }
    }

    #[test]
    fn each_case_has_its_own_line() {
        let tree = |cut, secrets| scope_line("Notes", Sees::Tree { cut, secrets });
        assert_eq!(tree(false, false), "Reading Notes's window, as it describes itself · nothing else on your screen");
        assert_eq!(tree(true, false), "Reading the first part of Notes's window · it was too long to read whole");
        assert_eq!(tree(false, true), "Reading Notes's window, as it describes itself · nothing else on your screen · password fields left out");
        assert!(tree(true, true).ends_with(" · password fields left out"));
        assert_eq!(scope_line("Notes", Sees::KeptLocal), "Notes's title only · you kept its contents on this computer");
        assert_eq!(scope_line("Notes", Sees::Private), "Notes's title only · it's on your private list");
        assert_eq!(scope_line("Notes", Sees::PrivateMode), "Notes's title only · Private mode is on");
        assert_eq!(scope_line("Notes", Sees::Pending), "Looking at Notes's window\u{2026}");
        assert_eq!(Sees::of("private_mode"), Sees::PrivateMode);
        assert_eq!(Sees::of("pending"), Sees::Pending);
        assert_eq!(scope_line("Notes", Sees::OtherAccount), "Notes's title only · it belongs to another account");
        assert_eq!(scope_line("Notes", Sees::NotProved), "Notes's title only · I couldn't read inside it");
        assert!(scope_line("Notes", Sees::Unanswered).starts_with("Notes's title only"));
    }

    #[test]
    fn the_reply_chooses_the_line() {
        let r = |v: serde_json::Value| Sees::from_reply(&v);
        assert_eq!(r(serde_json::json!({"sees":"tree","scope":"tree_cut","secrets_left_out":2})), Sees::Tree { cut: true, secrets: true });
        assert_eq!(r(serde_json::json!({"sees":"title","scope":"kept_local"})), Sees::KeptLocal);
        assert_eq!(r(serde_json::json!({"sees":"tree"})), Sees::Tree { cut: false, secrets: false });
        assert_eq!(r(serde_json::json!({"sees":"state"})), Sees::State);
        assert_eq!(r(serde_json::json!({"scope":"something new"})), Sees::Title);
    }
}
