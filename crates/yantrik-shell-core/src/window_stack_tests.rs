use super::*;

const NOTES: u64 = 1;
const SYSMON: u64 = 2;
const WEATHER: u64 = 3;
const SETTINGS: i32 = 7;
const FILES_SCREEN: i32 = 8;

fn app(id: u64) -> Key {
    Key::App(id)
}
fn screen(id: i32) -> Key {
    Key::Screen(id)
}

/// A stack with the apps open (none minimised), bottom first.
fn with_apps(ids: &[u64]) -> Stack {
    let mut s = Stack::new();
    let w: Vec<(u64, bool)> = ids.iter().map(|i| (*i, false)).collect();
    s.sync_apps(&w);
    s
}

/// Case 1: Notes open, Settings opened over it, Settings minimised from its title bar.
#[test]
fn case_1_minimising_a_screen_puts_the_app_under_it_back_on_the_desktop() {
    let mut s = with_apps(&[NOTES]);
    s.shell_shows(Some(SETTINGS));
    assert_eq!(s.visible(), [app(NOTES), screen(SETTINGS)].split_at(1).1, "Settings covers Notes");
    s.shell_shows(None);
    assert_eq!(s.visible(), [app(NOTES)], "Notes is on screen");
    assert_eq!(s.front(), Some(app(NOTES)));
    assert_eq!(s.plan(), [Request::ShowDesktop, Request::Activate(NOTES)]);
    assert!(s.is_minimized(screen(SETTINGS)));
}

/// Case 2 and 3: Settings, System Monitor over it, Notes over both; Notes minimised from the dock.
#[test]
fn case_2_and_3_the_window_above_the_screen_stays_on_screen() {
    let mut s = with_apps(&[]);
    s.shell_shows(Some(SETTINGS));
    s.sync_apps(&[(SYSMON, false)]);
    s.app_focused(SYSMON);
    s.sync_apps(&[(SYSMON, false), (NOTES, false)]);
    s.app_focused(NOTES);
    assert_eq!(s.click(app(NOTES)), Click::Minimise);
    s.sync_apps(&[(SYSMON, false), (NOTES, true)]);
    // System Monitor was above Settings, and still is.
    assert_eq!(s.visible(), [screen(SETTINGS), app(SYSMON)]);
    assert_eq!(s.plan(), [Request::ShowScreen(SETTINGS), Request::RaiseShell, Request::Activate(SYSMON)]);
    assert_eq!(s.front(), Some(app(SYSMON)));
    // Then Settings is put away: the bare desktop would have been wrong, System Monitor shows.
    s.shell_shows(None);
    assert_eq!(s.visible(), [app(SYSMON)]);
    assert_eq!(s.plan(), [Request::ShowDesktop, Request::Activate(SYSMON)]);
}

#[test]
fn nothing_visible_raises_the_desktop() {
    let mut s = with_apps(&[NOTES]);
    s.sync_apps(&[(NOTES, true)]);
    assert!(s.visible().is_empty());
    assert_eq!(s.front(), None);
    assert_eq!(s.plan(), [Request::ShowDesktop, Request::RaiseShell]);
}

/// The dock's click rule: top visible → minimise; minimised or covered → bring to the top.
#[test]
fn the_click_rule_reads_the_stack_not_the_focus() {
    // (stack bottom→top as (key, minimised), clicked, expected)
    let table: [(&[(Key, bool)], Key, Click); 6] = [
        (&[(app(NOTES), false)], app(NOTES), Click::Minimise),
        (&[(app(NOTES), true)], app(NOTES), Click::BringToTop),
        // Notes is "focused" per the compositor but the shell screen is above it: not visible.
        (&[(app(NOTES), false), (screen(SETTINGS), false)], app(NOTES), Click::BringToTop),
        (&[(app(NOTES), false), (screen(SETTINGS), false)], screen(SETTINGS), Click::Minimise),
        (&[(screen(SETTINGS), true), (app(NOTES), false)], screen(SETTINGS), Click::BringToTop),
        (&[(app(NOTES), false), (app(SYSMON), true)], app(NOTES), Click::Minimise),
    ];
    for (rows, key, want) in table {
        let mut s = Stack::new();
        for (k, down) in rows {
            s.bring_to_top(*k);
            if *down {
                s.minimize(*k);
            }
        }
        assert_eq!(s.click(key), want, "{rows:?} click {key:?}");
    }
}

#[test]
fn a_minimised_entry_is_never_in_front() {
    let mut s = with_apps(&[NOTES, SYSMON]);
    s.minimize(app(SYSMON));
    assert_eq!(s.front(), Some(app(NOTES)));
    s.minimize(app(NOTES));
    assert_eq!(s.front(), None);
    s.bring_to_top(app(SYSMON));
    assert_eq!(s.front(), Some(app(SYSMON)));
    assert!(!s.is_minimized(app(SYSMON)));
}

#[test]
fn closing_the_front_brings_the_next_one_down_forward() {
    let mut s = with_apps(&[NOTES, WEATHER]);
    s.shell_shows(Some(SETTINGS));
    s.close(screen(SETTINGS));
    s.shell_shows(None);
    assert_eq!(s.front(), Some(app(WEATHER)));
    s.sync_apps(&[(NOTES, false)]);
    assert_eq!(s.front(), Some(app(NOTES)));
    assert_eq!(s.plan(), [Request::ShowDesktop, Request::Activate(NOTES)]);
}

#[test]
fn only_one_screen_is_on_show() {
    let mut s = Stack::new();
    s.shell_shows(Some(SETTINGS));
    s.shell_shows(Some(FILES_SCREEN));
    assert!(s.is_minimized(screen(SETTINGS)) && !s.is_minimized(screen(FILES_SCREEN)));
    assert_eq!(s.shown_screen(), Some(FILES_SCREEN));
}

#[test]
fn a_deliberate_raise_over_the_apps_is_left_alone_until_the_stack_changes() {
    let mut s = with_apps(&[NOTES]);
    s.cover();
    assert_eq!(s.plan(), [Request::RaiseShell]);
    assert!(s.matches(Compositor::Shell));
    s.app_focused(NOTES);
    assert!(s.covers(), "a window taking focus is not the person's choice: the mark stays");
    s.uncover();
    assert!(!s.covers());
    assert_eq!(s.plan(), [Request::ShowDesktop, Request::Activate(NOTES)]);
}

/// A card is up (the shell covers on purpose). A program maps, minimises and closes windows: the
/// plan stays "raise the shell" and the mark is not lifted by any of it.
#[test]
fn a_program_cannot_lift_the_cover_by_changing_its_own_windows() {
    let mut s = with_apps(&[NOTES]);
    s.cover();
    s.sync_apps(&[(NOTES, false), (SYSMON, false)]);
    s.app_focused(SYSMON);
    s.sync_apps(&[(NOTES, true), (SYSMON, false)]);
    s.minimize(app(SYSMON));
    s.close(app(NOTES));
    assert!(s.covers());
    assert_eq!(s.plan(), [Request::RaiseShell]);
    assert!(s.matches(Compositor::Shell));
    assert!(!s.matches(Compositor::App(SYSMON)));
    // Only the person's own act lifts it.
    s.bring_to_top(app(SYSMON));
    assert!(!s.covers());
}

#[test]
fn nothing_is_applied_when_the_compositor_already_shows_the_stack() {
    let mut s = with_apps(&[NOTES]);
    s.shell_shows(Some(SETTINGS));
    s.shell_shows(None);
    assert!(!s.matches(Compositor::Shell), "the shell covers Notes: apply");
    assert!(s.matches(Compositor::App(NOTES)), "Notes is in front: nothing to do (the loop stops here)");
}

#[test]
fn the_gate_does_not_repeat_a_plan_inside_its_hold() {
    let mut g = Gate::default();
    let p = [Request::ShowDesktop, Request::Activate(NOTES)];
    assert!(g.allow(&p, 1_000));
    assert!(!g.allow(&p, 1_100));
    assert!(!g.allow(&[Request::RaiseShell], 1_200), "a different plan is held back too: no A, B, A");
    assert!(!g.allow(&p, 1_000 + Gate::HOLD_MS - 1));
    assert!(g.allow(&[Request::RaiseShell], 1_000 + Gate::HOLD_MS), "any plan after the hold");
}

/// The twenty-step walk: Notes (1), Settings (screen 7), Weather (3), System Monitor (2) and Files
/// (screen 8) open, in that order; each is minimised and restored in a scrambled order, from the
/// dock (`Press`) and from its title bar. The table is what a person must see after each step,
/// worked out by hand from the issue's rules: what is on screen bottom first (a screen hides
/// everything under it), what is in front, and the requests that make the compositor show it. The
/// dock's own order is a `yantrik-ui` test (`window_stack_live`), since it is `dock_model`'s.
#[test]
fn the_twenty_step_walk() {
    #[derive(Clone, Copy, Debug)]
    enum Step {
        /// A click on the entry's dock icon.
        Press(Key),
        /// Minimised from its own title bar.
        TitleBar(Key),
    }
    use Step::{Press, TitleBar};
    use Request::{Activate as Act, RaiseShell as Raise, ShowDesktop as Desk, ShowScreen as Scr};
    let (n, st, w, sm) = (app(NOTES), screen(SETTINGS), app(WEATHER), app(SYSMON));
    let fs = screen(FILES_SCREEN);
    let mut s = Stack::new();
    s.sync_apps(&[(NOTES, false)]);
    s.shell_shows(Some(SETTINGS));
    s.sync_apps(&[(NOTES, false), (WEATHER, false)]);
    s.app_focused(WEATHER);
    s.sync_apps(&[(NOTES, false), (WEATHER, false), (SYSMON, false)]);
    s.app_focused(SYSMON);
    s.shell_shows(Some(FILES_SCREEN));
    // (step, visible bottom first, front, requests)
    #[allow(clippy::type_complexity)]
    let walk: Vec<(Step, Vec<Key>, Option<Key>, Vec<Request>)> = vec![
        (TitleBar(fs), vec![n, w, sm], Some(sm), vec![Desk, Act(1), Act(3), Act(2)]),
        (Press(n), vec![w, sm, n], Some(n), vec![Desk, Act(3), Act(2), Act(1)]),
        (Press(st), vec![st], Some(st), vec![Scr(7), Raise]),
        (Press(sm), vec![st, sm], Some(sm), vec![Scr(7), Raise, Act(2)]),
        (Press(sm), vec![st], Some(st), vec![Scr(7), Raise]),
        (TitleBar(st), vec![w, n], Some(n), vec![Desk, Act(3), Act(1)]),
        (Press(w), vec![n, w], Some(w), vec![Desk, Act(1), Act(3)]),
        (Press(n), vec![w, n], Some(n), vec![Desk, Act(3), Act(1)]),
        (Press(fs), vec![fs], Some(fs), vec![Scr(8), Raise]),
        (Press(w), vec![fs, w], Some(w), vec![Scr(8), Raise, Act(3)]),
        (Press(w), vec![fs], Some(fs), vec![Scr(8), Raise]),
        (TitleBar(fs), vec![n], Some(n), vec![Desk, Act(1)]),
        (Press(sm), vec![n, sm], Some(sm), vec![Desk, Act(1), Act(2)]),
        (Press(st), vec![st], Some(st), vec![Scr(7), Raise]),
        (Press(n), vec![st, n], Some(n), vec![Scr(7), Raise, Act(1)]),
        (Press(n), vec![st], Some(st), vec![Scr(7), Raise]),
        (Press(st), vec![sm], Some(sm), vec![Desk, Act(2)]),
        (TitleBar(st), vec![sm], Some(sm), vec![Desk, Act(2)]),
        (Press(sm), vec![], None, vec![Desk, Raise]),
        (Press(w), vec![w], Some(w), vec![Desk, Act(3)]),
    ];
    assert_eq!(walk.len(), 20);
    for (i, (step, visible, front, requests)) in walk.into_iter().enumerate() {
        match step {
            Press(k) => match s.click(k) {
                Click::Minimise => minimise(&mut s, k),
                Click::BringToTop => bring(&mut s, k),
            },
            TitleBar(k) => minimise(&mut s, k),
        }
        assert_eq!(s.visible(), visible, "step {i} {step:?}: what is on screen");
        assert_eq!(s.front(), front, "step {i} {step:?}: what is in front");
        assert_eq!(s.plan(), requests, "step {i} {step:?}: what is asked of the compositor");
        for k in s.visible() {
            assert!(!s.is_minimized(k), "step {i}: {k:?} is minimised and on screen");
        }
    }
    // Close each: it leaves, and what was under it is what shows.
    s.close(sm);
    s.close(w);
    assert_eq!(s.entries().len(), 3);
    s.close(n);
    s.close(st);
    s.close(fs);
    assert!(s.entries().is_empty());
}

fn minimise(s: &mut Stack, k: Key) {
    s.minimize(k);
    if let Key::Screen(_) = k {
        s.shell_shows(None);
    }
}

fn bring(s: &mut Stack, k: Key) {
    match k {
        Key::App(id) => s.app_focused(id),
        Key::Screen(sc) => s.shell_shows(Some(sc)),
    }
}

#[test]
fn a_window_that_was_not_minimised_after_all_is_visible_where_it_was() {
    let mut s = with_apps(&[NOTES, SYSMON]);
    s.minimize(app(SYSMON));
    assert_eq!(s.front(), Some(app(NOTES)));
    s.unminimize(app(SYSMON));
    assert_eq!(s.front(), Some(app(SYSMON)));
    assert_eq!(s.visible(), [app(NOTES), app(SYSMON)]);
}

/// Round 2 (VM 541): `[notes, settings]` with Settings on top. A click on Notes brings Notes to the
/// top and the plan activates Notes, shell screen below it; the compositor already shows that.
#[test]
fn an_app_under_the_top_screen_is_brought_over_it() {
    let mut s = with_apps(&[NOTES]);
    s.shell_shows(Some(SETTINGS));
    assert_eq!(s.click(app(NOTES)), Click::BringToTop);
    s.app_focused(NOTES);
    assert_eq!(s.front(), Some(app(NOTES)));
    assert_eq!(s.plan(), [Request::ShowScreen(SETTINGS), Request::RaiseShell, Request::Activate(NOTES)]);
    assert!(s.matches(Compositor::App(NOTES)));
    // Raised on purpose a moment before: the click still wins (a change lifts the mark).
    let mut s = with_apps(&[NOTES]);
    s.shell_shows(Some(SETTINGS));
    s.cover();
    s.bring_to_top(app(NOTES));
    assert!(!s.covers());
    assert_eq!(s.front(), Some(app(NOTES)));
    // The screen's own icon brings it back over Notes.
    assert_eq!(s.click(screen(SETTINGS)), Click::BringToTop);
    s.bring_to_top(screen(SETTINGS));
    assert_eq!(s.plan(), [Request::ShowScreen(SETTINGS), Request::RaiseShell]);
}
