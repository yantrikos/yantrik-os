//! The words of the Settings row "Start work from my mail" (#1864), as one pure function of the status.
//!
//! Every decision about what the row says, and whether its switch can be pressed, is made in [`view`] from a
//! [`Status`] and nowhere else; the shell only fills the status from the one `Machine` and hands the result to
//! Slint. Nothing here knows an address, a subject or a title: the status carries counts, a time and words
//! this module's own table gives, and the view is made of those and of fixed sentences.
//!
//! "Checked 3 minutes ago" is the time of a check that **finished** (`last_check`), never of one that started.
//! What is read is headers only (the service's index holds no bodies); if that changes with I2 the sheet's
//! words change in the same PR.

pub const TITLE: &str = "Start work from my mail";

pub const NO_ACCOUNT: &str = "Add a mail account in Email first.";
pub const OFF: &str = "Off. Yantrik does not check your mail.";
pub const TURNING_ON: &str = "Turning on…";
pub const TURNING_OFF: &str = "Turning off…";
pub const TROUBLE: &str =
    "Yantrik couldn't check all your mail. Open Email to check your accounts.";
pub const PAUSED_PRIVATE: &str = "Paused while Private mode is on.";
pub const PAUSED_LOCKED: &str = "Paused while this desktop is locked.";
pub const CLEANUP_PENDING: &str = "Off. Removing what it had noted has not finished; it will be tried again when the desktop starts.";
pub const UNREADABLE: &str =
    "The setting could not be read, so nothing is read from your mail. Turn it off to start clean.";
pub const STALE_TURNING_ON: &str =
    "Turning on has not finished. Nothing is being read. Turn it off to start clean.";
pub const STALE_TURNING_OFF: &str =
    "Turning off has not finished. Nothing is being read. Turn it off again to finish.";
pub const NOT_CHECKING: &str = "On, but it is not checking. Turn it off and on again.";
pub const BUSY: &str = "A change is already in progress. Try again in a moment.";
pub const CLEANING_REFUSAL: &str =
    "Removing what it had noted has not finished yet. Try again in a moment.";

pub const ON_SHEET: &str = "Yantrik will check your mail every five minutes while this desktop is unlocked. It looks at who wrote, when, the subject line and whom you have written to in the last year, and keeps a list of these on this computer until you turn this off. New mail that may matter is read once by an AI model on this computer or on your own network, never by one in the cloud, and its text is not kept. What needs you shows up in For you. It does not send, move or delete anything, and mail that is already there raises nothing.";
pub const TURN_ON: &str = "Turn on";
pub const NOT_NOW: &str = "Not now";
pub const TURN_OFF: &str = "Turn off";
pub const KEEP_ON: &str = "Keep on";

/// The switch, as the one `Machine` holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Off,
    TurningOn,
    On,
    TurningOff,
}

/// Which sheet is up, if any. The shell keeps it for the visit; it is not the switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sheet {
    #[default]
    None,
    TurnOn,
    TurnOff,
}

/// Why a press was not taken, in the row's own terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NoAccount,
    Cleaning,
    Busy,
    /// A fixed sentence of the Machine's (never a server's words, never an address).
    Other(String),
}

/// Everything the row is made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The state file could be read and holds words this code knows.
    pub readable: bool,
    pub switch: Switch,
    /// A change is really being made now (the Machine's change lock is held). Only then is the switch locked.
    pub in_flight: bool,
    /// The clock that checks is running. "On" is only said while it is.
    pub running: bool,
    /// A removal after the last Off has not committed.
    pub cleanup_pending: bool,
    /// How many accounts the email service's file holds; `None` is not known (never zero).
    pub accounts_on_file: Option<usize>,
    /// The service's own answer, once a check has finished (it wins over the file while On).
    pub accounts: Option<usize>,
    /// Unix seconds of the last check that finished, and now.
    pub last_check: Option<i64>,
    pub now: i64,
    /// The adapter's one bit: some account could not be checked. No cause, no count.
    pub trouble: bool,
    /// Notes from mail not shown yet, from a count that completed; `None` when not known.
    pub unseen: Option<usize>,
    pub private_mode: bool,
    pub locked: bool,
    pub sheet: Sheet,
    /// The count the Off sheet shows: from `unseen` at the moment it was opened.
    pub sheet_unseen: Option<usize>,
    /// What the last Off of this visit removed (the committed number), `None` when nothing was removed this visit
    /// or it could not finish.
    pub removed: Option<usize>,
    pub refusal: Option<Refusal>,
    /// The shell could not write the note that says cards of mail may be showing (or are owed away): it asks for
    /// no card, and the row says so.
    pub cards_unwritable: bool,
}

impl Status {
    /// A fresh row: nothing known, off, nothing said.
    pub fn off() -> Status {
        Status {
            readable: true,
            switch: Switch::Off,
            in_flight: false,
            running: false,
            cleanup_pending: false,
            accounts_on_file: None,
            accounts: None,
            last_check: None,
            now: 0,
            trouble: false,
            unseen: None,
            private_mode: false,
            locked: false,
            sheet: Sheet::None,
            sheet_unseen: None,
            removed: None,
            refusal: None,
            cards_unwritable: false,
        }
    }
}

/// What the row shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub title: &'static str,
    /// The main line under the title.
    pub line: String,
    /// More lines, joined by a newline: the notes not shown yet, the trouble, why a press was refused. Empty when none.
    pub extra: String,
    /// The switch's position.
    pub on: bool,
    /// Whether the switch can be pressed.
    pub enabled: bool,
    pub sheet: Sheet,
    pub sheet_text: String,
    pub confirm: &'static str,
    pub cancel: &'static str,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// "just now", "3 minutes ago", "2 hours ago", "4 days ago".
pub fn ago(seconds: i64) -> String {
    let s = seconds.max(0);
    match s {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} ago", plural((s / 60) as usize, "minute", "minutes")),
        3600..=86_399 => format!("{} ago", plural((s / 3600) as usize, "hour", "hours")),
        _ => format!("{} ago", plural((s / 86_400) as usize, "day", "days")),
    }
}

/// The accounts the row may say, and whether the account is there to be turned on: the service's answer wins
/// while a check has finished; otherwise the file's count; `None` is not known and is never read as none.
fn known_accounts(s: &Status) -> Option<usize> {
    if s.switch == Switch::On && s.last_check.is_some() {
        s.accounts
    } else {
        s.accounts_on_file
    }
}

/// Whether a refusal is still true of the row as it is now; a line that is no longer true is not said.
fn refusal_holds(r: &Refusal, s: &Status) -> bool {
    match r {
        Refusal::NoAccount => !matches!(known_accounts(s), Some(n) if n > 0),
        Refusal::Cleaning => s.cleanup_pending,
        Refusal::Busy => s.in_flight,
        // A sentence about a change that did not happen: not said once the row is On and checking.
        Refusal::Other(_) => !(s.switch == Switch::On && s.running),
    }
}

fn refusal_line(r: &Refusal) -> String {
    match r {
        Refusal::NoAccount => NO_ACCOUNT.to_string(),
        Refusal::Cleaning => CLEANING_REFUSAL.to_string(),
        Refusal::Busy => BUSY.to_string(),
        Refusal::Other(words) => words.clone(),
    }
}

/// The off sheet's words. The count is the one the person is shown: absent stays absent.
pub fn off_sheet(unseen: Option<usize>) -> String {
    let removal = match unseen {
        Some(0) => "No unseen notes will be removed.".to_string(),
        Some(n) => format!(
            "{} you haven't acted on will be removed.",
            plural(n, "unseen note", "unseen notes")
        ),
        None => "Unseen notes you haven't acted on will be removed.".to_string(),
    };
    format!("Turning this off stops mail checks and clears the mail index. {removal} Your emails and notes you've seen or acted on stay.")
}

/// "Off. 12 notes removed."
pub fn removed_line(n: usize) -> String {
    match n {
        0 => "Off. No notes removed.".to_string(),
        n => format!("Off. {} removed.", plural(n, "note", "notes")),
    }
}

/// The row, from the status. The whole of the row's wording is decided here.
/// What the row says when the note for the cards of mail cannot be written.
pub const CARDS_UNWRITABLE: &str = "Mail cards are off: this computer's disk cannot be written";

pub fn view(s: &Status) -> View {
    let mut v = View {
        title: TITLE,
        line: String::new(),
        extra: String::new(),
        on: false,
        enabled: true,
        sheet: s.sheet,
        sheet_text: String::new(),
        confirm: "",
        cancel: "",
    };
    match s.sheet {
        Sheet::None => {}
        Sheet::TurnOn => {
            v.sheet_text = ON_SHEET.to_string();
            v.confirm = TURN_ON;
            v.cancel = NOT_NOW;
        }
        Sheet::TurnOff => {
            v.sheet_text = off_sheet(s.sheet_unseen);
            v.confirm = TURN_OFF;
            v.cancel = KEEP_ON;
        }
    }
    if let Some(r) = s.refusal.as_ref().filter(|r| refusal_holds(r, s)) {
        v.extra = refusal_line(r);
    }
    if s.cards_unwritable && v.extra.is_empty() {
        v.extra = CARDS_UNWRITABLE.to_string();
    }
    // A state that cannot be read: nothing is read from mail. Off can still be pressed; On cannot.
    if !s.readable {
        v.line = UNREADABLE.to_string();
        v.on = true;
        return v;
    }
    match s.switch {
        // The switch is locked only while a change is really being made. A turning that nothing is doing is
        // said as what it is, and Off can be pressed: nothing is being read.
        Switch::TurningOn if s.in_flight => {
            v.line = TURNING_ON.to_string();
            v.enabled = false;
        }
        Switch::TurningOn => {
            v.line = STALE_TURNING_ON.to_string();
            v.on = true;
        }
        Switch::TurningOff if s.in_flight => {
            v.line = TURNING_OFF.to_string();
            v.on = true;
            v.enabled = false;
        }
        Switch::TurningOff => {
            v.line = STALE_TURNING_OFF.to_string();
            v.on = true;
        }
        Switch::Off if s.cleanup_pending => {
            v.line = CLEANUP_PENDING.to_string();
            v.enabled = false;
        }
        Switch::Off => {
            if known_accounts(s) == Some(0) {
                v.line = NO_ACCOUNT.to_string();
                v.enabled = false;
                // The same sentence is not said twice.
                if s.refusal == Some(Refusal::NoAccount) {
                    v.extra.clear();
                }
            } else if let Some(n) = s.removed {
                v.line = removed_line(n);
            } else {
                v.line = OFF.to_string();
            }
        }
        Switch::On => {
            v.on = true;
            if s.cleanup_pending {
                // Cannot happen with a sound file (a removal owed reads as Off); said as Off, never as On.
                v.on = false;
                v.line = CLEANUP_PENDING.to_string();
                v.enabled = false;
                return v;
            }
            if !s.running {
                v.line = NOT_CHECKING.to_string();
            } else if s.private_mode {
                v.line = PAUSED_PRIVATE.to_string();
            } else if s.locked {
                v.line = PAUSED_LOCKED.to_string();
            } else {
                let checked = match s.last_check {
                    Some(t) => format!("Checked {}", ago(s.now - t)),
                    None => "Not checked yet".to_string(),
                };
                v.line = match s.accounts {
                    Some(n) if s.last_check.is_some() => {
                        format!("On. {checked} · {}", plural(n, "account", "accounts"))
                    }
                    _ => format!("On. {checked}"),
                };
                // One plain line each, never an address: the service's own answer is "some account could not
                // be checked", so that is all the row can say about trouble.
                let mut lines: Vec<String> = Vec::new();
                if let Some(n) = s.unseen.filter(|n| *n > 0) {
                    lines.push(format!(
                        "{} from mail it has not shown you yet",
                        plural(n, "note", "notes")
                    ));
                }
                if s.trouble {
                    lines.push(TROUBLE.to_string());
                }
                if !v.extra.is_empty() {
                    lines.push(std::mem::take(&mut v.extra));
                }
                v.extra = lines.join("\n");
                if known_accounts(s) == Some(0) {
                    v.line = NO_ACCOUNT.to_string();
                }
            }
        }
    }
    v
}

/// What the Turn on button does with a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// It is the person's press.
    Take,
    /// It may be a click meant for another window: nothing happens and the sheet stays to be answered.
    Refuse,
    /// The sheet is no longer the question that was asked: it closes and nothing happens.
    Close,
}

/// Whether a press on Turn on is the person's. `drawn_for` is how long the sheet has been drawn (`None`: never),
/// `raised_since_drawn` whether the shell came forward after it was drawn, `just_raised` whether it came forward
/// within `guard` (the approval card's own, `card_watch::just_raised()`). A press within `guard` of the sheet being
/// drawn is refused too: the click that opened it is not the click that answers it.
pub fn turn_on_press(
    drawn_for: Option<std::time::Duration>,
    raised_since_drawn: bool,
    just_raised: bool,
    guard: std::time::Duration,
) -> Press {
    let Some(drawn_for) = drawn_for else {
        return Press::Close;
    };
    if raised_since_drawn {
        return Press::Close;
    }
    if just_raised || drawn_for < guard {
        return Press::Refuse;
    }
    Press::Take
}

/// A sheet stays up only while the shell is the window in front. `front` is the title of the window in front, `None`
/// when the compositor's stream is not being followed (then nothing can be said to have left).
pub fn sheet_stays_open(front: Option<&str>, shell_title: &str) -> bool {
    front.is_none_or(|t| t == shell_title)
}

#[cfg(test)]
mod tests;
