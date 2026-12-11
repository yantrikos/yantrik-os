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
    assert!(!s.covers());
    assert_eq!(s.plan(), [Request::ShowDesktop, Request::Activate(NOTES)]);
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
    assert!(g.allow(&[Request::RaiseShell], 1_200), "a different plan goes");
    assert!(g.allow(&p, 1_200 + Gate::HOLD_MS), "and the same one after the hold");
}

/// The twenty-step walk: Notes, Settings, Weather, System Monitor and Files (a screen) open;
/// each is minimised and restored in a scrambled order. After every step the visible set is what
/// the stack says, nothing minimised is visible, the front is the top visible one, and the dock's
/// order (the order things were opened) has not moved.
#[test]
fn the_twenty_step_walk() {
    #[derive(Clone, Copy, Debug)]
    enum Step {
        Press(Key),
        /// Minimised from its own title bar (screens) or by the app's own button.
        TitleBar(Key),
    }
    use Step::{Press, TitleBar};
    let opened = [app(NOTES), screen(SETTINGS), app(WEATHER), app(SYSMON), screen(FILES_SCREEN)];
    let mut s = Stack::new();
    let mut dock: Vec<Key> = Vec::new();
    let open = |s: &mut Stack, dock: &mut Vec<Key>, k: Key| {
        dock.push(k);
        match k {
            Key::App(id) => {
                let mut w: Vec<(u64, bool)> = s.entries().iter().filter_map(|(k, d)| if let Key::App(i) = k { Some((*i, *d)) } else { None }).collect();
                w.push((id, false));
                s.sync_apps(&w);
                s.app_focused(id);
            }
            Key::Screen(sc) => s.shell_shows(Some(sc)),
        }
    };
    for k in opened {
        open(&mut s, &mut dock, k);
    }
    let walk = [
        TitleBar(screen(FILES_SCREEN)), Press(app(NOTES)), Press(screen(SETTINGS)), Press(app(SYSMON)), Press(app(SYSMON)),
        TitleBar(screen(SETTINGS)), Press(app(WEATHER)), Press(app(NOTES)), Press(screen(FILES_SCREEN)), Press(app(WEATHER)),
        Press(app(WEATHER)), TitleBar(screen(FILES_SCREEN)), Press(app(SYSMON)), Press(screen(SETTINGS)), Press(app(NOTES)),
        Press(app(NOTES)), Press(screen(SETTINGS)), TitleBar(screen(SETTINGS)), Press(app(SYSMON)), Press(app(WEATHER)),
    ];
    assert_eq!(walk.len(), 20);
    for (n, step) in walk.iter().enumerate() {
        match *step {
            Press(k) => match s.click(k) {
                Click::Minimise => minimise(&mut s, k),
                Click::BringToTop => bring(&mut s, k),
            },
            TitleBar(k) => minimise(&mut s, k),
        }
        let visible = s.visible();
        for k in &visible {
            assert!(!s.is_minimized(*k), "step {n} {step:?}: {k:?} is minimised and visible");
        }
        let front = s.front();
        assert_eq!(visible.last().copied(), front, "step {n} {step:?}: the top visible is the front");
        // Everything not minimised and not under the screen is visible.
        for (k, down) in s.entries() {
            if !down && matches!(k, Key::App(_)) {
                let covered = s.shown_screen().is_some_and(|sc| {
                    let e = s.entries();
                    let ip = e.iter().position(|(x, _)| *x == k).unwrap();
                    let is = e.iter().position(|(x, _)| *x == screen(sc)).unwrap();
                    ip < is
                });
                assert_eq!(visible.contains(&k), !covered, "step {n} {step:?}: {k:?}");
            }
        }
        // What the plan ends on is the front.
        let plan = s.plan();
        match front {
            Some(Key::App(id)) => assert_eq!(plan.last(), Some(&Request::Activate(id)), "step {n}"),
            Some(Key::Screen(sc)) => assert_eq!(plan, [Request::ShowScreen(sc), Request::RaiseShell], "step {n}"),
            None => assert_eq!(plan, [Request::ShowDesktop, Request::RaiseShell], "step {n}"),
        }
        // The dock's order did not move: it is the order of opening, whatever the stack does.
        assert_eq!(dock, opened, "step {n}");
    }
    // Close each: it leaves, and the next one down comes forward.
    let mut remaining = opened.to_vec();
    while let Some(k) = remaining.pop() {
        s.close(k);
        dock.retain(|d| *d != k);
        assert_eq!(dock, remaining);
        assert!(!s.contains(k));
        if let Some(f) = s.front() {
            assert!(remaining.contains(&f));
        }
    }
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
    s.app_focused(NOTES);
    assert!(!s.covers());
    assert_eq!(s.front(), Some(app(NOTES)));
    // The screen's own icon brings it back over Notes.
    assert_eq!(s.click(screen(SETTINGS)), Click::BringToTop);
    s.bring_to_top(screen(SETTINGS));
    assert_eq!(s.plan(), [Request::ShowScreen(SETTINGS), Request::RaiseShell]);
}
