//! What the bubble says it sees: the shell's `sees` word and the scope line (#1498).

/// What the shell read of the window for an ask (the `sees` of its reply).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sees {
    /// The app's own state (`state`).
    State,
    /// The title only (`title`, and anything the shell does not say).
    #[default]
    Title,
}

impl Sees {
    /// From the shell's word. Anything but `state` is the title: the claim that says less.
    pub fn of(word: &str) -> Sees {
        if word == "state" {
            Sees::State
        } else {
            Sees::Title
        }
    }
}

/// The line that says what the bubble sees. Always shown: the person is told what is looked at.
pub fn scope_line(app_name: &str, sees: Sees) -> String {
    match sees {
        Sees::State => format!("Reading {app_name}'s own state · nothing else on your screen"),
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
        for sees in [Sees::State, Sees::Title] {
            // The bubble is 300 px wide at 12 px: the line is one that elides, not wraps, and a
            // long app name is cut by the elide, so only the fixed part is held short.
            assert!(scope_line("", sees).chars().count() <= 60, "{sees:?}");
        }
    }
}
