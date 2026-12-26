//! A trip said somewhere else, and what came of it (#1985). "Here is Bangalore." is said only when Resident was told or is being
//! started with a pipe; otherwise the line says what is so, and the person's words are forgotten, never kept for a later Resident.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The program is not installed.
    Missing,
    /// It started, or was asked to, without the pipe the words go on.
    NoPipe,
    /// A Resident is open that this shell has no pipe to (it was started some other way).
    NotOurs,
    /// The switch is off, or Private mode or the lock came between.
    Shut,
    /// A Resident that is ours was there, and did not take it (one line a second).
    Again,
}

/// What is so, from what the shell saw: whether the installed program is there, and whether a Resident is open.
pub fn why(installed: bool, open: bool) -> Why {
    match (installed, open) {
        (_, true) => Why::NotOurs,
        (false, false) => Why::Missing,
        (true, false) => Why::NoPipe,
    }
}

impl Why {
    /// One plain line. The lane adds "Ask the Mind instead" where a mind can think.
    pub fn line(self) -> &'static str {
        match self {
            Why::Missing => "Resident is not installed on this computer.",
            Why::NoPipe => "Resident did not start the way it can be told a trip.",
            Why::NotOurs => "Resident is open already, but not from here, so it cannot be told a trip.",
            Why::Shut => "Resident is not available just now.",
            Why::Again => "Resident did not take that just now. Say it once more.",
        }
    }
}
