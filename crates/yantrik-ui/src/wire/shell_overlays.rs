//! The bar's panels (Today, Quick Settings, the power menu, the clipboard, the cheat sheet) opening
//! and closing, and the shell's other overlays closing (the Lens, the launcher, the switcher, the
//! palette).
//!
//! **Opening.** They open from the bar, from keybinds and from the control surface, and the one
//! place all three arrive is the `changed` hook in app.slint that fires `shell-overlay-opened`.
//! Two things happen when it does: the shell comes in front of whatever app window is over it
//! (`raise_shell`, which also marks the shell as covering on purpose), and the clipboard loads its
//! entries.
//!
//! **Closing** (#1653). Every one of those overlays fires `shell-overlay-closed` (the Lens,
//! `lens-closed`) when it closes, whatever closed it. When none of them is still open,
//! `window_stack_live::cover_ended` ends the covering, and the apps the stack says were visible
//! are put back over the desktop, so a closed panel never leaves the desktop over apps the person
//! had open. A choice made in an overlay (an app picked in the switcher or the launcher) tells the
//! stack first, so the close does not put the old front window back over the chosen one. While an
//! approval card waits, closing does nothing: the card owns what is in front.

use slint::{ComponentHandle, Model};

use crate::app_context::AppContext;
use crate::App;

/// Every ordinary shell overlay (#1709): at most one is the foreground interaction.
///
/// Pending approvals, vault prompts, login and lock are not here: they are trusted surfaces with
/// their own cancellation rules, and nothing in this file can approve, decline or dismiss one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Overlay {
    Launcher,
    Lens,
    Today,
    QuickSettings,
    Network,
    Battery,
    PowerMenu,
    Changes,
    Clipboard,
    CheatSheet,
    ModeMenu,
    MindsPopover,
    Palette,
    TaskbarMenu,
    MindsPeek,
    Switcher,
}

impl Overlay {
    pub(crate) const ALL: [Overlay; 16] = [
        Overlay::Launcher,
        Overlay::Lens,
        Overlay::Today,
        Overlay::QuickSettings,
        Overlay::Network,
        Overlay::Battery,
        Overlay::PowerMenu,
        Overlay::Changes,
        Overlay::Clipboard,
        Overlay::CheatSheet,
        Overlay::ModeMenu,
        Overlay::MindsPopover,
        Overlay::Palette,
        Overlay::TaskbarMenu,
        Overlay::MindsPeek,
        Overlay::Switcher,
    ];

    /// The name `ordinary-overlay-opened` is fired with, and `describe shell` reports.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Overlay::Launcher => "launcher",
            Overlay::Lens => "lens",
            Overlay::Today => "today",
            Overlay::QuickSettings => "quick-settings",
            Overlay::Network => "network",
            Overlay::Battery => "battery",
            Overlay::PowerMenu => "power-menu",
            Overlay::Changes => "changes",
            Overlay::Clipboard => "clipboard",
            Overlay::CheatSheet => "cheat-sheet",
            Overlay::ModeMenu => "mode-menu",
            Overlay::MindsPopover => "minds-popover",
            Overlay::Palette => "palette",
            Overlay::TaskbarMenu => "taskbar-menu",
            Overlay::MindsPeek => "minds-peek",
            Overlay::Switcher => "switcher",
        }
    }

    fn from_name(kind: &str) -> Option<Overlay> {
        Overlay::ALL.into_iter().find(|o| o.name() == kind)
    }

    fn is_open(self, ui: &App) -> bool {
        match self {
            Overlay::Launcher => ui.get_app_grid_open(),
            Overlay::Lens => ui.get_lens_open(),
            Overlay::Today => ui.get_today_open(),
            Overlay::QuickSettings => ui.get_quick_settings_open(),
            Overlay::Network => ui.get_network_open(),
            Overlay::Battery => ui.get_battery_popover_open(),
            Overlay::PowerMenu => ui.get_power_menu_open(),
            Overlay::Changes => ui.get_changes_open(),
            Overlay::Clipboard => ui.get_clip_panel_open(),
            Overlay::CheatSheet => ui.get_cheat_sheet_open(),
            Overlay::ModeMenu => ui.get_mind_menu_open(),
            Overlay::MindsPopover => ui.get_minds_panel_open(),
            Overlay::Palette => ui.get_command_palette_open(),
            Overlay::TaskbarMenu => ui.get_taskbar_menu_open(),
            Overlay::MindsPeek => ui.global::<crate::MindPanelState>().get_peek(),
            Overlay::Switcher => ui.get_alt_tab_open(),
        }
    }

    /// Put it away. Closing the mode menu clears its confirmation and audit view from the
    /// property's own `changed` handler in app.slint, so every way of closing does. The Lens's
    /// draft and conversation are not touched: only its open flag is.
    fn put_away(self, ui: &App) {
        match self {
            Overlay::Launcher => ui.set_app_grid_open(false),
            Overlay::Lens => ui.set_lens_open(false),
            Overlay::Today => ui.set_today_open(false),
            Overlay::QuickSettings => ui.set_quick_settings_open(false),
            Overlay::Network => ui.set_network_open(false),
            Overlay::Battery => ui.set_battery_popover_open(false),
            Overlay::PowerMenu => ui.set_power_menu_open(false),
            Overlay::Changes => ui.set_changes_open(false),
            Overlay::Clipboard => ui.set_clip_panel_open(false),
            Overlay::CheatSheet => ui.set_cheat_sheet_open(false),
            Overlay::ModeMenu => ui.set_mind_menu_open(false),
            Overlay::MindsPopover => ui.set_minds_panel_open(false),
            Overlay::Palette => ui.set_command_palette_open(false),
            Overlay::TaskbarMenu => ui.set_taskbar_menu_open(false),
            Overlay::MindsPeek => ui.global::<crate::MindPanelState>().set_peek(false),
            Overlay::Switcher => {
                crate::control_switcher::forget();
                ui.set_alt_tab_open(false)
            }
        }
    }
}

/// The one account of which ordinary overlays an opening displaces. Pure, so the invariant is
/// tested for every ordered pair without a window.
///
/// Two overlays are hosted by another and stay: the mode menu opens from the Lens's own mode
/// chip, so the Lens remains under it; and the Lens opening in focus mode shows the Minds look
/// beside it on purpose (it is covered while the Lens is up, see `mind-panel-covered`).
pub(crate) fn displaced_by(opened: Overlay, open_now: &[Overlay]) -> Vec<Overlay> {
    open_now
        .iter()
        .copied()
        .filter(|o| *o != opened)
        .filter(|o| !(opened == Overlay::ModeMenu && *o == Overlay::Lens))
        .filter(|o| !(opened == Overlay::Lens && *o == Overlay::MindsPeek))
        .collect()
}

/// The shell's overlay coordinator (#1709). Every ordinary overlay announces its opening through
/// `ordinary-overlay-opened` (the `changed` hooks in app.slint, which every way of opening goes
/// through: a click, a key, the dock, the control surface), and this puts the others away in the
/// same event-loop turn, before the next frame.
pub(crate) struct OverlayCoordinator;

/// What an ordinary opener says when a card is waiting.
pub(crate) const REVIEW_FIRST: &str = "Review the request first.";

thread_local! {
    /// The card (by id) the person was last told to review first.
    static LAST_TOLD: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Whether to say `REVIEW_FIRST` now: once per pending card. `None` (no card waits) forgets.
pub(crate) fn should_tell(last: &mut Option<String>, card: Option<&str>) -> bool {
    match card {
        None => {
            *last = None;
            false
        }
        Some(c) if last.as_deref() == Some(c) => false,
        Some(c) => {
            *last = Some(c.to_string());
            true
        }
    }
}

pub(crate) fn review_first_toast() -> crate::ToastData {
    crate::ToastData {
        id: "local:review-first".into(),
        app_name: "Yantrik".into(),
        summary: REVIEW_FIRST.into(),
        body: "".into(),
        urgency: 1,
        icon_char: "!".into(),
        actions: slint::ModelRc::new(slint::VecModel::<crate::ToastActionData>::default()),
        thumbnail: Default::default(),
        has_thumbnail: false,
    }
}

impl OverlayCoordinator {
    pub(crate) fn open_now(ui: &App) -> Vec<Overlay> {
        Overlay::ALL.into_iter().filter(|o| o.is_open(ui)).collect()
    }

    /// A caller that is about to open `overlay` itself (the control surface, the dock) puts away
    /// what it displaces first, so its answer, and `describe shell`, are true on return rather
    /// than one event-loop turn later. The announcement from app.slint then finds nothing to do.
    ///
    /// Returns whether `overlay` may open. While an approval card waits, nothing but the Lens
    /// (which hosts the card in chat mode) may: no room is cleared, the blocked opener is told
    /// once per card (`REVIEW_FIRST` through the toast queue), and the answer is `false`. A caller
    /// that gets `false` must not open its overlay.
    #[must_use]
    pub(crate) fn make_room(ui: &App, overlay: Overlay) -> bool {
        if Self::blocked_by_card(ui, overlay) {
            Self::tell_review_first(ui);
            return false;
        }
        for other in displaced_by(overlay, &Self::open_now(ui)) {
            other.put_away(ui);
        }
        true
    }

    fn blocked_by_card(ui: &App, overlay: Overlay) -> bool {
        ui.get_pending_approvals().row_count() > 0 && overlay != Overlay::Lens
    }

    /// Say `REVIEW_FIRST` once per pending card, never on every key press.
    fn tell_review_first(ui: &App) {
        let card = ui.get_pending_approvals().row_data(0).map(|r| r.id.to_string()).unwrap_or_default();
        let first = LAST_TOLD.with(|last| should_tell(&mut last.borrow_mut(), Some(&card)));
        if first {
            crate::wire::toast::push(ui, review_first_toast(), 1);
        }
    }

    /// `opened` just came up: put away what it displaces. While an approval card waits, an
    /// ordinary opener is put straight back (the card owns the front), and nothing else changes.
    pub(crate) fn opened(ui: &App, kind: &str) {
        let Some(opened) = Overlay::from_name(kind) else { return };
        // Every panel's own handler raises the shell after this one; the page it opens on is known to the stack by then.
        super::open_screens::note_before_a_raise(ui.get_current_screen());
        if Self::blocked_by_card(ui, opened) {
            opened.put_away(ui);
            Self::tell_review_first(ui);
            return;
        }
        if ui.get_pending_approvals().row_count() == 0 {
            LAST_TOLD.with(|last| should_tell(&mut last.borrow_mut(), None));
        }
        for other in displaced_by(opened, &Self::open_now(ui)) {
            other.put_away(ui);
        }
    }

    /// What `overlay` says with nothing up and nothing blocking.
    pub(crate) fn describe_gated() -> serde_json::Value {
        serde_json::json!({ "kind": "none", "child": "", "focus": "shell", "open": Vec::<&str>::new(), "blocked_by_approval": false })
    }

    /// `describe shell` under `overlay`: the foreground overlay, its child view, and where the
    /// keyboard is.
    pub(crate) fn describe(ui: &App) -> serde_json::Value {
        // Locked, onboarding or Private: no overlay is reported, and none is said to be blocked by an
        // approval card, which is what the person cannot see then (#1708).
        if crate::attention::describe_gated() {
            return Self::describe_gated();
        }
        let open = Self::open_now(ui);
        // The Lens hosting the mode menu is the one pair that may both be up; the menu is in front.
        let kind = open.iter().rev().find(|o| **o != Overlay::Lens).or(open.first()).map(|o| o.name()).unwrap_or("none");
        let child = if ui.get_mind_menu_open() && ui.get_mind_menu_confirming() {
            "bypass confirmation"
        } else if ui.get_mind_menu_open() && ui.get_mind_menu_audit_open() {
            "audit"
        } else if ui.get_minds_panel_open() && ui.get_minds_panel_adding() {
            "add account"
        } else {
            ""
        };
        let focus = match kind {
            "launcher" | "palette" | "clipboard" | "cheat-sheet" | "lens" => "search",
            "none" => "shell",
            _ => "overlay",
        };
        serde_json::json!({
            "kind": kind,
            "child": child,
            "focus": focus,
            "open": open.iter().map(|o| o.name()).collect::<Vec<_>>(),
            "blocked_by_approval": ui.get_pending_approvals().row_count() > 0,
        })
    }
}

/// Whether any ordinary overlay is open now: the set the mind panel treats as covering
/// (`mind-panel-covered`) plus the menus, derived from the same list as the coordinator.
fn any_overlay_open(ui: &App) -> bool {
    !OverlayCoordinator::open_now(ui).is_empty()
}

#[cfg(test)]
mod close_hook_tests {
    fn src_of_wire() -> String {
        let src = include_str!("shell_overlays.rs");
        let at = src.rfind("let ended = move ||").expect("the close handler");
        src[at..].chars().take(600).collect()
    }

    /// `any_overlay_open` names every property `mind-panel-covered` names: an overlay added to one
    /// and not the other would let the apps come back over it.
    #[test]
    fn any_overlay_open_names_every_property_the_mind_panel_treats_as_covering() {
        let app = include_str!("../../../yantrik-ui-slint/ui/app.slint");
        let at = app.find("property <bool> mind-panel-covered:").expect("the covering set");
        let expr = &app[at..at + app[at..].find(';').unwrap()];
        let names: Vec<&str> = expr
            .split("root.")
            .skip(1)
            .map(|t| t.split(|c: char| !(c.is_alphanumeric() || c == '-')).next().unwrap())
            .filter(|n| n.ends_with("-open"))
            .collect();
        assert!(names.len() >= 11, "read the set: {names:?}");
        let wire = &src_of_wire();
        assert!(wire.contains("timer_census::upgrade"), "the close hook runs one turn after the close");
        let src = include_str!("shell_overlays.rs");
        // Both come from the one list: `any_overlay_open` asks the coordinator, and the
        // coordinator's `is_open` names each property.
        let body = &src[src.find("fn is_open").unwrap()..];
        let body = &body[..body.find("fn put_away").unwrap()];
        for n in names {
            let getter = format!("get_{}()", n.replace('-', "_"));
            assert!(body.contains(&getter), "the coordinator's list does not name {n}");
        }
    }
}

pub fn wire(ui: &App, ctx: &AppContext) {
    // Every ordinary overlay's opening, from any path, puts the others away (#1709).
    {
        let weak = ui.as_weak();
        ui.on_ordinary_overlay_opened(move |kind| {
            if let Some(ui) = weak.upgrade() {
                OverlayCoordinator::opened(&ui, kind.as_str());
            }
        });
    }
    // Follow the actual inset, including opening, dragging and leaving chat mode.
    ui.on_chat_inset_changed(|width| {
        if width > 0. {
            crate::voice::shortcut::chat_inset(width.ceil() as i32);
        } else {
            crate::window_stack_live::beside_chat(false);
            crate::voice::shortcut::beside_chat("", 0);
        }
    });
    let clip = ctx.clip_history.clone();
    // The Lens, a bar panel, the launcher, the switcher or the palette closed (#1653), however it
    // was closed: the shell stops covering the apps on purpose, so the apps that were visible are
    // visible again. Not while another of them is still open (one closes as the next opens), and
    // not while a card waits (`window_stack_live` leaves that to the card).
    {
        let weak = ui.as_weak();
        // One event-loop turn after the close (as `dock_live` does for the ×): a handler that
        // closes an overlay and shows a screen in the same turn has fed the screen to the stack by
        // then, so the apps are not put back over a screen that is about to be shown.
        let ended = move || {
            let _ = crate::timer_census::upgrade(&weak, concat!(file!(), ":", line!()), |ui| {
                if !any_overlay_open(&ui) {
                    crate::window_stack_live::cover_ended();
                }
            });
        };
        ui.on_shell_overlay_closed(ended.clone());
        ui.on_lens_closed(ended);
    }
    let weak = ui.as_weak();
    ui.on_shell_overlay_opened(move |kind| {
        // The panels are drawn by the shell's own window, which sits behind an app window that
        // is in front of it: from Notes the bar's power button "worked" and showed nothing,
        // like the launcher before it (#219). A Wayland client cannot raise itself, so it asks;
        // when the compositor will not, say so where a panel that never appeared can be traced.
        if let Err(why) = crate::windows::raise_shell() {
            tracing::warn!(%kind, %why, "A panel opened, but the shell could not be brought in front of the window over it");
        }
        if kind == "clipboard" {
            if let Some(ui) = weak.upgrade() {
                super::clipboard::refresh_on_open(&ui, &clip);
            }
        }
        if kind == "quick-settings" {
            if let Some(ui) = weak.upgrade() {
                super::audio::refresh_output_name(&ui);
            }
        }
        if kind == "today" {
            if let Some(ui) = weak.upgrade() {
                super::today::refresh_on_open(&ui);
            }
        }
        if kind == "cheat-sheet" {
            if let Some(ui) = weak.upgrade() {
                super::cheat_sheet::refresh_on_open(&ui);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    /// The panels open behind an app window unless something brings the shell forward, and the
    /// clipboard shows last time's search and entries unless something refreshes it. Both are
    /// this one handler's job, for all three ways of opening.
    #[test]
    fn opening_a_panel_brings_the_shell_forward_and_refreshes_the_clipboard() {
        let source = include_str!("shell_overlays.rs");
        // Split, so this test's own text is not what the search finds.
        let first = source.find(concat!("fn ", "opened(ui: &App")).expect("the coordinator");
        assert!(source[first..first + 500].contains("note_before_a_raise(ui.get_current_screen())"), "the page is noted before any raise");
        let app = include_str!("../../../yantrik-ui-slint/ui/app.slint");
        for (note, raise) in [("(\"launcher\")", "self.app-grid-opened()"), ("(\"lens\")", "root.lens-opened()")] {
            let line = app.lines().find(|l| l.contains(raise)).expect(raise);
            assert!(line.find(note).unwrap() < line.find(raise).unwrap(), "{line}");
        }
        let start = source.find(concat!("ui.on_shell_overlay_", "opened(")).expect("the opened handler");
        let end = start + source[start..].find("\n    });").expect("its end");
        let handler = &source[start..end];
        assert!(
            handler.contains(concat!("crate::windows::raise_", "shell()")),
            "a panel opening must bring the shell's window forward. Handler as written:\n{handler}"
        );
        assert!(
            handler.contains("refresh_on_open"),
            "the clipboard must refresh its entries when it opens. Handler as written:\n{handler}"
        );
    }

    /// The clipboard used to find out it had been opened by polling the flag every 200 ms.
    #[test]
    fn the_clipboard_no_longer_polls_for_being_opened() {
        let source = include_str!("clipboard.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        assert!(!code.contains("Timer"), "a timer watching `clip-panel-open` wakes the shell for nothing; the open hook does this");
    }
}

#[cfg(test)]
mod coordinator_tests {
    use super::*;

    /// The invariant, for every ordered pair: after `b` opens over `a`, at most one ordinary
    /// overlay is left in front, except the two hosted pairs.
    #[test]
    fn opening_any_overlay_leaves_one_in_front() {
        for a in Overlay::ALL {
            for b in Overlay::ALL {
                let displaced = displaced_by(b, &[a, b]);
                let left: Vec<Overlay> = [a, b].into_iter().filter(|o| !displaced.contains(o)).collect::<Vec<_>>();
                let mut left = left;
                left.dedup();
                let hosted = (b == Overlay::ModeMenu && a == Overlay::Lens) || (b == Overlay::Lens && a == Overlay::MindsPeek);
                assert!(left.len() <= 1 || hosted, "{a:?} then {b:?} leaves {left:?}");
                assert!(left.contains(&b), "{b:?} is the one that stays");
            }
        }
    }

    #[test]
    fn opening_the_same_overlay_again_displaces_nothing() {
        for a in Overlay::ALL {
            assert!(displaced_by(a, &[a]).is_empty());
        }
    }

    /// Every overlay `mind-panel-covered` and the menus draw has a name the hook is fired with.
    #[test]
    fn every_overlay_announces_its_opening() {
        let app = include_str!("../../../yantrik-ui-slint/ui/app.slint");
        for o in Overlay::ALL {
            assert!(
                app.contains(&format!("ordinary-overlay-opened(\"{}\")", o.name())),
                "app.slint never announces `{}`",
                o.name()
            );
            assert_eq!(Overlay::from_name(o.name()), Some(o));
        }
        // Every place that sets the Minds peek announces it, in app.slint or through the desk
        // bridge's `minds-peek-opened` (wired to the same announcement).
        let bridge = include_str!("../../../yantrik-ui-slint/ui/components/desk_bridge.slint");
        for (name, text) in [("app.slint", app), ("desk_bridge.slint", bridge)] {
            // Every occurrence, not only the first.
            let sites: Vec<usize> = text.match_indices("MindPanelState.peek = true").map(|(at, _)| at).collect();
            assert!(!sites.is_empty() || name == "app.slint", "{name}: read the peek's setters");
            for at in sites {
                let rest = &text[at..];
                let after = rest.split_once(';').map_or("", |(_, r)| r);
                let next = after.split(';').next().unwrap_or("");
                assert!(
                    next.contains("ordinary-overlay-opened(\"minds-peek\")") || next.contains("minds-peek-opened()"),
                    "{name} sets the peek without announcing it: at byte {at}: {next}"
                );
            }
        }
        assert!(app.contains("minds-peek-opened => { root.ordinary-overlay-opened(\"minds-peek\"); }"));
    }

    /// A blocked opener is told, through the toast queue, once per card.
    #[test]
    fn a_blocked_opener_is_told_once_per_card() {
        let mut last = None;
        assert!(should_tell(&mut last, Some("a")));
        assert!(!should_tell(&mut last, Some("a")), "not on every key press");
        assert!(should_tell(&mut last, Some("b")), "a new card is told again");
        assert!(!should_tell(&mut last, None));
        assert!(should_tell(&mut last, Some("b")), "after the card is gone");
        assert_eq!(review_first_toast().summary.as_str(), REVIEW_FIRST);
    }

    /// The blocked path pushes the toast and clears no room; every caller checks the answer.
    #[test]
    fn the_blocked_path_pushes_the_toast_and_clears_nothing() {
        let src = include_str!("shell_overlays.rs");
        let body = &src[src.find("pub(crate) fn make_room").unwrap()..];
        let body = &body[..body.find("fn blocked_by_card").unwrap()];
        let blocked = body.find("blocked_by_card(ui, overlay)").unwrap();
        let tell = body.find("tell_review_first(ui)").unwrap();
        let ret = body.find("return false").unwrap();
        let clears = body.find("put_away").unwrap();
        assert!(blocked < tell && tell < ret && ret < clears, "{body}");
        let t = &src[src.find("fn tell_review_first").unwrap()..];
        let t = &t[..t.find("\n    }\n").unwrap()];
        assert!(t.contains("toast::push(ui, review_first_toast(), 1)"), "{t}");
        for (file, text) in [
            ("control_overlays.rs", include_str!("../control_overlays.rs")),
            ("control.rs", include_str!("../control.rs")),
            ("wire/dock.rs", include_str!("dock.rs")),
        ] {
            for line in text.lines().filter(|l| l.contains("OverlayCoordinator::make_room(") && !l.contains("assert")) {
                assert!(line.contains("if ") || !line.trim_end().ends_with(';'), "{file} ignores make_room's answer: {line}");
            }
        }
    }

    /// Every Rust place that sets an ordinary overlay's open flag to true asks the coordinator in
    /// the same function (`make_room`, and acts on the answer), or is listed here with why it need
    /// not. A path that never asks, and is not listed, fails.
    #[test]
    fn every_place_that_opens_an_ordinary_overlay_asks_the_coordinator() {
        const FLAGS: [&str; 14] = [
            "set_app_grid_open", "set_lens_open", "set_today_open", "set_quick_settings_open", "set_network_open",
            "set_battery_popover_open", "set_power_menu_open", "set_clip_panel_open", "set_cheat_sheet_open",
            "set_mind_menu_open", "set_minds_panel_open", "set_command_palette_open", "set_taskbar_menu_open",
            "set_alt_tab_open",
        ];
        // (file, flag, how many sites): opened from a click, key or UI event, never from a control
        // answer that claims what is on the screen. The `changed` hook in app.slint announces the
        // opening, which puts the rest away and puts a blocked one straight back with the toast
        // (`opened`). The Lens is never blocked by a card (it hosts it).
        const UI_EVENT_OPENERS: [(&str, &str, usize); 13] = [
            ("picker/mod.rs", "set_lens_open", 1),
            ("wire/minds_panel.rs", "set_lens_open", 1),
            ("wire/command_palette.rs", "set_quick_settings_open", 1),
            ("wire/command_palette.rs", "set_power_menu_open", 1),
            ("wire/command_palette.rs", "set_lens_open", 1),
            ("wire/command_palette.rs", "set_command_palette_open", 1),
            ("wire/lens.rs", "set_command_palette_open", 1),
            ("wire/launcher.rs", "set_lens_open", 1),
            ("wire/onboarding.rs", "set_lens_open", 1),
            ("wire/window_switcher.rs", "set_taskbar_menu_open", 1),
            ("wire/for_you.rs", "set_lens_open", 1),
            ("wire/callbacks.rs", "set_lens_open", 3),
            // `publish` draws the card for a switcher that `open` has already asked room for.
            ("control_switcher.rs", "set_alt_tab_open", 1),
        ];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![root.clone()];
        let mut seen: std::collections::HashMap<(String, &str), usize> = Default::default();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let file = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
                let text = std::fs::read_to_string(&path).unwrap();
                // Test modules and this file's own lists are not openers.
                let text = text.split("#[cfg(test)]").next().unwrap_or("");
                let lines: Vec<&str> = text.lines().collect();
                for (n, line) in lines.iter().enumerate() {
                    let Some(flag) = FLAGS.iter().find(|f| line.contains(&format!("{f}(true)"))) else { continue };
                    let before = lines[n.saturating_sub(60)..n].join("\n");
                    if before.contains("OverlayCoordinator::make_room(") {
                        continue;
                    }
                    *seen.entry((file.clone(), *flag)).or_default() += 1;
                }
            }
        }
        for ((file, flag), n) in &seen {
            let allowed = UI_EVENT_OPENERS.iter().find(|(f, g, _)| f == file && g == flag).map_or(0, |e| e.2);
            assert!(
                *n <= allowed,
                "{file} opens an ordinary overlay with {flag}(true) ({n} place(s), {allowed} listed) without asking OverlayCoordinator::make_room first"
            );
        }
        // The two the review named, by name.
        let sw = include_str!("../control_switcher.rs");
        assert!(sw[sw.find("pub fn open(").unwrap()..].contains("OverlayCoordinator::make_room(ui, crate::wire::shell_overlays::Overlay::Switcher)"));
        let ap = include_str!("../control_approvals.rs");
        assert!(ap.contains("make_room(&ui, crate::wire::shell_overlays::Overlay::ModeMenu)"));
        // And putting the switcher away drops its state.
        let me = include_str!("shell_overlays.rs");
        assert!(me.contains("crate::control_switcher::forget();"));
    }

    /// Escape in the mode menu takes the confirmation, then the audit view, then the menu; it
    /// sets none of the choices (`mind-mode-chosen`, `mind-bypass-chosen`).
    #[test]
    fn escape_in_the_mode_menu_goes_innermost_first_and_chooses_nothing() {
        let app = include_str!("../../../yantrik-ui-slint/ui/app.slint");
        let at = app.find("if root.mind-menu-open && event.text == Key.Escape").expect("the mode menu's Escape");
        let body = &app[at..at + app[at..].find("return accept;").expect("the handler's end")];
        let c = body.find("mind-menu-confirming = false").unwrap();
        let a = body.find("mind-menu-audit-open = false").unwrap();
        let m = body.find("else { root.mind-menu-open = false; }").unwrap();
        assert!(c < a && a < m, "{body}");
        assert!(!body.contains("chosen"), "Escape chooses nothing: {body}");
    }
}
