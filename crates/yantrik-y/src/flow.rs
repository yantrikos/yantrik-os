//! What Super+Y does, as a state machine with no Wayland and no UI in it, so every rule is a test.
//!
//! The compositor tells this client nothing it did not ask for. The order is fixed by the
//! protocol (packaging/labwc/yantrik-window-locator-unstable-v1.xml): `armed`, then `focused`,
//! then the `window` answer, then `capture`, then the `picture`. A step that does not follow
//! from the one before is dropped, so an answer for a request this client never made (a stale
//! serial, a window it did not ask about) is never drawn.

/// The most a picture is asked to be, each side. The compositor holds it to 16..2048 too.
pub const PICTURE_SIDE: u32 = 1_280;

/// A window the compositor named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Located {
    pub id: u32,
    pub app: String,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub private: bool,
}

/// How the person asked: the audit line says which.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gesture {
    #[default]
    SuperY,
    Drag,
}

impl Gesture {
    /// What the shell is told (and writes in its audit line).
    pub fn as_arg(self) -> &'static str {
        match self {
            Gesture::SuperY => "Super+Y",
            Gesture::Drag => "drag",
        }
    }
}

/// What the client does next. `main` carries these out; nothing here touches a connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Send `focused(serial)`.
    AskFocused(u32),
    /// Send `capture(id, max, max)`.
    Capture(u32),
    /// Draw the grey line: the window is private, or the OS is. Nothing was captured.
    Refuse(&'static str),
    /// Say that nothing could be shown, and why, in a line.
    Nothing(&'static str),
    /// The picture is in: open the bubble over this window, asked by this gesture.
    Bubble(Located, Picture, Gesture),
}

/// A picture the compositor sent: premultiplied ARGB8888, as the protocol gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub bytes: Vec<u8>,
}

/// The words of the refusal, one place.
pub const PRIVATE_LINE: &str = "That one's private, even from me.";
pub const NOTHING_LINE: &str = "Nothing to look at here.";
pub const PRIVATE_MODE_LINE: &str = "Private mode is on, so I'm not looking at anything.";

#[derive(Debug, Default)]
enum Phase {
    #[default]
    Idle,
    /// `focused(serial)` is out.
    Asked(u32),
    /// `capture(id)` is out, for this window.
    Capturing(Located),
}

/// The state of one press of Super+Y.
#[derive(Debug, Default)]
pub struct Flow {
    phase: Phase,
    serial: u32,
    gesture: Gesture,
}

impl Flow {
    /// The person pressed the key. `private_mode`: the OS is in private mode, in which this
    /// client refuses everything and asks the compositor for nothing.
    pub fn armed(&mut self, private_mode: bool) -> Vec<Step> {
        self.phase = Phase::Idle;
        self.gesture = Gesture::SuperY;
        if private_mode {
            return vec![Step::Refuse(PRIVATE_MODE_LINE)];
        }
        self.serial = self.serial.wrapping_add(1);
        self.phase = Phase::Asked(self.serial);
        vec![Step::AskFocused(self.serial)]
    }

    /// The compositor answered `focused` with a window.
    pub fn window(&mut self, serial: u32, w: Located) -> Vec<Step> {
        if !matches!(self.phase, Phase::Asked(s) if s == serial) {
            return vec![];
        }
        self.begin_capture(w)
    }

    /// The person let go of the Y over this window. From here on it is the path Super+Y takes:
    /// `Capture`, then the picture, then `Bubble`. The compositor answers the capture of an `at`
    /// window only after the release, which is now.
    pub fn dropped(&mut self, w: Located, private_mode: bool) -> Vec<Step> {
        self.phase = Phase::Idle;
        self.gesture = Gesture::Drag;
        if private_mode {
            return vec![Step::Refuse(PRIVATE_MODE_LINE)];
        }
        self.begin_capture(w)
    }

    /// A drag began (or ended without a drop): whatever a press was waiting for is stale.
    pub fn reset(&mut self) {
        self.phase = Phase::Idle;
    }

    /// The one place a located window becomes a capture, for either gesture.
    fn begin_capture(&mut self, w: Located) -> Vec<Step> {
        // The desktop shell has no app id: a window that cannot say what it is is held back too.
        if w.private || w.app.is_empty() {
            // Named, never titled, never pictured: the compositor would refuse the capture, and
            // this does not ask.
            self.phase = Phase::Idle;
            return vec![Step::Refuse(PRIVATE_LINE)];
        }
        let id = w.id;
        self.phase = Phase::Capturing(w);
        vec![Step::Capture(id)]
    }

    /// The compositor answered `focused` with no window.
    pub fn none(&mut self, serial: u32) -> Vec<Step> {
        if !matches!(self.phase, Phase::Asked(s) if s == serial) {
            return vec![];
        }
        self.phase = Phase::Idle;
        vec![Step::Nothing(NOTHING_LINE)]
    }

    /// The picture arrived.
    pub fn picture(&mut self, id: u32, picture: Picture) -> Vec<Step> {
        match std::mem::take(&mut self.phase) {
            Phase::Capturing(w) if w.id == id => vec![Step::Bubble(w, picture, self.gesture)],
            other => {
                self.phase = other;
                vec![]
            }
        }
    }

    /// The compositor would not give a picture. `private` is the compositor's own refusal for a
    /// window on its private list, which the flag should already have caught.
    pub fn capture_failed(&mut self, id: u32, reason: CaptureFailure) -> Vec<Step> {
        match std::mem::take(&mut self.phase) {
            Phase::Capturing(w) if w.id == id => vec![Step::Refuse(match reason {
                CaptureFailure::Private => PRIVATE_LINE,
                CaptureFailure::Locked => "The screen is locked.",
                CaptureFailure::Throttled => "Too many looks at once. Try again in a moment.",
                CaptureFailure::Gone => "That window went away.",
                CaptureFailure::StillDragging => "Let go of the Y first, then I'll look.",
                CaptureFailure::Other => "I couldn't look at that window.",
            })],
            other => {
                self.phase = other;
                vec![]
            }
        }
    }

    /// Whether a press is in progress.
    pub fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    /// Give up: no answer came in time.
    pub fn timed_out(&mut self) -> Vec<Step> {
        if self.busy() {
            self.phase = Phase::Idle;
            vec![Step::Nothing("The compositor didn't answer.")]
        } else {
            vec![]
        }
    }
}

/// Why the compositor gave no picture (the protocol's `capture_failure`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureFailure {
    Private,
    Locked,
    Throttled,
    Gone,
    /// An `at` window asked for while the button was still held.
    StillDragging,
    Other,
}

impl CaptureFailure {
    pub fn from_code(code: u32) -> CaptureFailure {
        match code {
            5 => CaptureFailure::Private,
            2 => CaptureFailure::Locked,
            3 => CaptureFailure::Throttled,
            6 => CaptureFailure::StillDragging,
            1 => CaptureFailure::Gone,
            _ => CaptureFailure::Other,
        }
    }
}

/// The kind of window, as far as the title and the app say. Phase 4 grows this into the OS's own
/// written table of quips; here it picks the suggestions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Terminal,
    Editor,
    Browser,
    Mail,
    Files,
    Other,
}

/// The kind of window an app id (or, failing that, a title) names. Case does not matter.
pub fn kind_of(app: &str, title: &str) -> Kind {
    let app = app.to_lowercase();
    let title = title.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| app.contains(w));
    if has(&["terminal", "foot", "alacritty", "kitty", "xterm", "konsole"]) {
        Kind::Terminal
    } else if has(&["editor", "code", "vim", "gedit", "kate"]) {
        Kind::Editor
    } else if has(&[
        "firefox", "chrom", "browser", "epiphany", "brave", "vivaldi",
    ]) {
        Kind::Browser
    } else if has(&["mail", "thunderbird", "geary"]) {
        Kind::Mail
    } else if has(&["files", "nautilus", "thunar", "dolphin", "pcmanfm"]) {
        Kind::Files
    } else if title.contains(" — mozilla firefox") || title.contains("- google chrome") {
        Kind::Browser
    } else {
        Kind::Other
    }
}

/// Up to three suggestions for a kind of window. Short enough to be chips.
pub fn suggestions(kind: Kind) -> [&'static str; 3] {
    match kind {
        Kind::Terminal => ["Explain this", "Fix it", "Why again?"],
        Kind::Editor => ["What does this do?", "Find a bug", "Tidy it up"],
        Kind::Browser => ["Summarise", "What it means for me", "Anything odd?"],
        Kind::Mail => ["Summarise", "Draft a reply", "What's asked of me?"],
        Kind::Files => ["What's in here?", "What's biggest?", "Anything odd?"],
        Kind::Other => ["What is this?", "Summarise", "Anything odd?"],
    }
}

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

/// What a window is called in a label: its title when it has one, else its app's name.
pub fn window_name(w: &Located) -> String {
    let title = w.title.trim();
    if title.is_empty() {
        app_name(&w.app)
    } else {
        // One line: a long title is cut at a character boundary.
        let mut t: String = title.chars().take(40).collect();
        if title.chars().count() > 40 {
            t.push('…');
        }
        t
    }
}

/// A name a person reads for an app id: `org.yantrik.Editor` → `Editor`, `foot` → `Foot`. An
/// empty id is "this window".
pub fn app_name(app: &str) -> String {
    let last = app.rsplit(['.', '/']).find(|s| !s.is_empty()).unwrap_or("");
    let last = last.strip_prefix("yantrik-").unwrap_or(last);
    let mut chars = last.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => "this window".to_string(),
    }
}

/// How far the bubble's pin overhangs the window's right edge, in pixels.
pub const OVERHANG: i32 = 10;

/// Where the bubble's top-left goes, in layout coordinates, for a window and a bubble of
/// `bubble` size on an output of `output` size: its left edge (the pin) overhangs the window's
/// right edge, its top is the window's top, and it stays on the screen.
pub fn bubble_origin(window: &Located, bubble: (u32, u32), output: (u32, u32)) -> (i32, i32) {
    let (bw, bh) = (bubble.0 as i32, bubble.1 as i32);
    let (ow, oh) = (output.0 as i32, output.1 as i32);
    let right = window.x.saturating_add(window.width as i32);
    let x = right.saturating_sub(OVERHANG).clamp(0, (ow - bw).max(0));
    let y = window.y.clamp(0, (oh - bh).max(0));
    (x, y)
}

/// The picture size to ask for: the most the compositor allows, at most [`PICTURE_SIDE`].
pub fn picture_ask() -> (u32, u32) {
    (PICTURE_SIDE, PICTURE_SIDE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: u32, private: bool) -> Located {
        Located {
            id,
            app: "org.yantrik.Editor".into(),
            title: "notes.md".into(),
            x: 100,
            y: 80,
            width: 800,
            height: 600,
            private,
        }
    }

    fn pic() -> Picture {
        Picture {
            width: 2,
            height: 1,
            stride: 8,
            bytes: vec![0; 8],
        }
    }

    #[test]
    fn the_order_is_armed_focused_window_capture_picture() {
        let mut f = Flow::default();
        assert_eq!(f.armed(false), vec![Step::AskFocused(1)]);
        assert_eq!(f.window(1, win(7, false)), vec![Step::Capture(7)]);
        assert_eq!(
            f.picture(7, pic()),
            vec![Step::Bubble(win(7, false), pic(), Gesture::SuperY)]
        );
        assert!(!f.busy());
    }

    /// Both gestures end in the same steps: a drop is `Capture`, then `Bubble`, as Super+Y is,
    /// and only the gesture the audit line names differs.
    #[test]
    fn a_drop_takes_the_same_path_as_super_y() {
        let mut keyed = Flow::default();
        keyed.armed(false);
        let by_key = keyed.window(1, win(7, false));
        let mut dragged = Flow::default();
        let by_drag = dragged.dropped(win(7, false), false);
        assert_eq!(by_key, by_drag, "the same capture step");
        assert_eq!(
            dragged.picture(7, pic()),
            vec![Step::Bubble(win(7, false), pic(), Gesture::Drag)]
        );
        assert_eq!(Gesture::Drag.as_arg(), "drag");
        assert_eq!(Gesture::SuperY.as_arg(), "Super+Y");
        // The next press of the key is Super+Y again.
        dragged.armed(false);
        dragged.window(1, win(7, false));
        assert_eq!(
            dragged.picture(7, pic())[0],
            Step::Bubble(win(7, false), pic(), Gesture::SuperY)
        );
    }

    #[test]
    fn a_drop_on_a_private_window_or_in_private_mode_captures_nothing() {
        let mut f = Flow::default();
        assert_eq!(
            f.dropped(win(7, true), false),
            vec![Step::Refuse(PRIVATE_LINE)]
        );
        assert!(f.picture(7, pic()).is_empty());
        assert_eq!(
            f.dropped(win(7, false), true),
            vec![Step::Refuse(PRIVATE_MODE_LINE)]
        );
        assert!(!f.busy());
        // The compositor's own answer while the button is still held is a line, not a bubble.
        f.dropped(win(7, false), false);
        assert_eq!(
            f.capture_failed(7, CaptureFailure::from_code(6)),
            vec![Step::Refuse("Let go of the Y first, then I'll look.")]
        );
    }

    #[test]
    fn a_label_is_the_title_else_the_app() {
        let mut w = win(1, false);
        assert_eq!(window_name(&w), "notes.md");
        w.title = "  ".into();
        assert_eq!(window_name(&w), "Editor");
        w.title = "x".repeat(60);
        assert_eq!(window_name(&w).chars().count(), 41);
    }

    #[test]
    fn a_private_window_is_never_captured() {
        let mut f = Flow::default();
        f.armed(false);
        assert_eq!(f.window(1, win(7, true)), vec![Step::Refuse(PRIVATE_LINE)]);
        assert!(!f.busy());
        assert!(
            f.picture(7, pic()).is_empty(),
            "a picture nobody asked for is not drawn"
        );
    }

    #[test]
    fn private_mode_refuses_everything_and_asks_for_nothing() {
        let mut f = Flow::default();
        assert_eq!(f.armed(true), vec![Step::Refuse(PRIVATE_MODE_LINE)]);
        assert!(!f.busy());
        assert!(f.window(1, win(7, false)).is_empty());
    }

    #[test]
    fn an_answer_for_another_request_is_dropped() {
        let mut f = Flow::default();
        f.armed(false);
        assert!(f.window(99, win(7, false)).is_empty(), "a stale serial");
        assert!(f.none(99).is_empty());
        f.window(1, win(7, false));
        assert!(f.picture(8, pic()).is_empty(), "another window's picture");
        assert!(f.busy(), "still waiting for 7's");
        assert!(f.capture_failed(8, CaptureFailure::Gone).is_empty());
    }

    #[test]
    fn a_failed_capture_says_why_in_a_line() {
        let mut f = Flow::default();
        f.armed(false);
        f.window(1, win(7, false));
        assert_eq!(
            f.capture_failed(7, CaptureFailure::from_code(5)),
            vec![Step::Refuse(PRIVATE_LINE)]
        );
        f.armed(false);
        f.window(2, win(7, false));
        assert_eq!(
            f.capture_failed(7, CaptureFailure::from_code(2)),
            vec![Step::Refuse("The screen is locked.")]
        );
    }

    #[test]
    fn a_new_press_starts_over() {
        let mut f = Flow::default();
        f.armed(false);
        assert_eq!(f.armed(false), vec![Step::AskFocused(2)]);
        assert!(
            f.window(1, win(7, false)).is_empty(),
            "the first press's answer is stale"
        );
    }

    #[test]
    fn nothing_in_front_is_said_and_a_timeout_ends_the_press() {
        let mut f = Flow::default();
        f.armed(false);
        assert!(matches!(f.none(1)[..], [Step::Nothing(_)]));
        f.armed(false);
        assert!(matches!(f.timed_out()[..], [Step::Nothing(_)]));
        assert!(f.timed_out().is_empty());
    }

    #[test]
    fn kinds_come_from_the_app_and_each_has_three_suggestions() {
        assert_eq!(kind_of("foot", ""), Kind::Terminal);
        assert_eq!(kind_of("org.yantrik.Editor", ""), Kind::Editor);
        assert_eq!(kind_of("firefox", ""), Kind::Browser);
        assert_eq!(kind_of("", "x — Mozilla Firefox"), Kind::Browser);
        assert_eq!(kind_of("", "untitled"), Kind::Other);
        for k in [
            Kind::Terminal,
            Kind::Editor,
            Kind::Browser,
            Kind::Mail,
            Kind::Files,
            Kind::Other,
        ] {
            assert!(suggestions(k)
                .iter()
                .all(|s| !s.is_empty() && s.chars().count() <= 20));
        }
    }

    #[test]
    fn the_scope_line_names_the_app() {
        assert_eq!(app_name("org.yantrik.Editor"), "Editor");
        assert_eq!(app_name("yantrik-terminal"), "Terminal");
        assert_eq!(app_name("firefox"), "Firefox");
        assert_eq!(app_name(""), "this window");
    }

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

    #[test]
    fn the_bubble_overhangs_the_right_edge_and_stays_on_screen() {
        let w = win(1, false);
        assert_eq!(bubble_origin(&w, (360, 340), (1920, 1080)), (890, 80));
        // A window against the right edge: the bubble is pushed back in.
        let mut edge = win(1, false);
        edge.x = 1200;
        edge.width = 700;
        assert_eq!(bubble_origin(&edge, (360, 340), (1920, 1080)).0, 1560);
        // A window that starts above the screen.
        let mut high = win(1, false);
        high.y = -40;
        assert_eq!(bubble_origin(&high, (360, 340), (1920, 1080)).1, 0);
    }

    #[test]
    fn the_bubble_stays_on_a_1280_wide_output_at_either_edge_and_full_width() {
        let out = (1280, 720);
        let at = |x: i32, width: u32| {
            let mut w = win(1, false);
            w.x = x;
            w.width = width;
            bubble_origin(&w, (360, 340), out)
        };
        // Right edge: the overhang does not fit, so the bubble moves left to be whole.
        let (x, _) = at(760, 520);
        assert_eq!(x, 1280 - 360);
        // Left edge: the overhang fits and is kept.
        assert_eq!(at(0, 400).0, 400 - OVERHANG);
        // Full width: still whole, against the right side.
        let (x, y) = at(0, 1280);
        assert_eq!((x, y), (1280 - 360, 80));
        for left in [0, 400, 760] {
            let (x, y) = at(left, 1280 - left as u32);
            assert!(x >= 0 && x + 360 <= 1280 && y >= 0 && y + 340 <= 720);
        }
    }

    #[test]
    fn no_app_id_is_held_back_and_nothing_has_its_own_line() {
        let mut f = Flow::default();
        f.armed(false);
        let mut shell = win(1, false);
        shell.app = String::new();
        assert_eq!(f.window(1, shell), vec![Step::Refuse(PRIVATE_LINE)]);
        f.armed(false);
        assert_eq!(f.none(2), vec![Step::Nothing(NOTHING_LINE)]);
    }
}
