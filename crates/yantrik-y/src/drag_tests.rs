//! Tests of [`crate::drag`].

use super::*;
use std::cell::Cell;
use std::rc::Rc;

fn win(id: u32, app: &str, private: bool) -> Located {
    Located {
        id,
        app: app.into(),
        title: "Notes".into(),
        x: 100,
        y: 50,
        width: 400,
        height: 300,
        private,
    }
}

/// An overlay that counts how many are alive.
struct Guard(Rc<Cell<i32>>);
impl Guard {
    fn new(alive: &Rc<Cell<i32>>) -> Guard {
        alive.set(alive.get() + 1);
        Guard(alive.clone())
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

fn held(alive: &Rc<Cell<i32>>) -> Held<Guard> {
    let mut h = Held::default();
    h.begin(Guard::new(alive), Drag::new((10, 10)));
    assert_eq!(alive.get(), 1, "the overlay is up while the button is held");
    assert!(h.holding());
    h
}

#[test]
fn at_is_asked_at_most_sixty_times_a_second() {
    let t0 = Instant::now();
    let mut d = Drag::new((0, 0));
    let mut asked = 0;
    // A pointer that reports every millisecond for two seconds, always somewhere new.
    for ms in 0..2000u64 {
        let now = t0 + Duration::from_millis(ms);
        if d.moved((ms as i32, 5), now).is_some() {
            asked += 1;
        }
    }
    assert!(asked <= 120, "{asked} in two seconds");
    assert!(asked >= 100, "{asked}: it still follows");
    // Two moves inside one interval: one request; the timer's poll sends the rest after it.
    let mut d = Drag::new((0, 0));
    assert!(d.moved((1, 1), t0).is_some());
    assert!(d.moved((2, 2), t0 + Duration::from_millis(5)).is_none());
    assert!(d.poll(t0 + Duration::from_millis(10)).is_none());
    let call = d.poll(t0 + AT_EVERY).expect("the last position is sent");
    assert_eq!((call.x, call.y), (2, 2));
    assert!(
        d.poll(t0 + AT_EVERY * 3).is_none(),
        "nothing new, nothing asked"
    );
}

#[test]
fn at_serials_cannot_be_taken_for_focused_ones() {
    let t0 = Instant::now();
    let mut d = Drag::new((0, 0));
    let a = d.moved((101, 51), t0).unwrap();
    let b = d.moved((102, 52), t0 + AT_EVERY).unwrap();
    assert!(a.serial & SERIAL_BIT != 0 && b.serial & SERIAL_BIT != 0);
    assert_ne!(a.serial, b.serial);
}

#[test]
fn the_label_names_the_window_and_never_a_private_ones() {
    assert_eq!(Hover::Nothing.label(), None);
    assert_eq!(
        Hover::Private.label().as_deref(),
        Some("That one's private, even from me.")
    );
    let l = Hover::Window(win(1, "org.yantrik.Notes", false))
        .label()
        .unwrap();
    assert_eq!(l, "Ask about Notes");
    // A private window's flag wins over its name, and an app that has no id is private too.
    let mut d = Drag::new((0, 0));
    let a = d.moved((101, 51), Instant::now()).unwrap();
    d.window(a.serial, win(2, "vault", true));
    assert_eq!(d.hover, Hover::Private);
    let b = d.moved((102, 52), Instant::now() + AT_EVERY).unwrap();
    d.window(b.serial, win(3, "", false));
    assert_eq!(d.hover, Hover::Private);
}

#[test]
fn a_drop_over_a_window_ends_the_overlay_and_names_the_window() {
    let alive = Rc::new(Cell::new(0));
    let mut h = held(&alive);
    let t0 = Instant::now();
    let call = h.drag_mut().unwrap().moved((200, 100), t0).unwrap();
    assert_eq!(call.x, 200);
    h.drag_mut()
        .unwrap()
        .window(call.serial, win(7, "notes", false));
    let out = h.release(t0 + Duration::from_millis(30)).unwrap();
    assert_eq!(out, Outcome::Drop(win(7, "notes", false)));
    assert_eq!(alive.get(), 0, "the overlay is gone on release");
    assert!(!h.alive());
}

#[test]
fn a_drop_on_the_wallpaper_or_a_private_window_is_not_a_drop() {
    for (hover, want) in [
        (None, Outcome::Wallpaper),
        (Some(win(1, "vault", true)), Outcome::Private),
    ] {
        let alive = Rc::new(Cell::new(0));
        let mut h = held(&alive);
        let t0 = Instant::now();
        let c = h.drag_mut().unwrap().moved((200, 100), t0).unwrap();
        match hover {
            Some(w) => h.drag_mut().unwrap().window(c.serial, w),
            None => {
                h.drag_mut().unwrap().none(c.serial, false);
            }
        }
        assert_eq!(h.release(t0).unwrap(), want);
        assert_eq!(alive.get(), 0);
    }
    // Released before anything was asked: nothing is under the Y.
    let alive = Rc::new(Cell::new(0));
    let mut h = held(&alive);
    assert_eq!(h.release(Instant::now()).unwrap(), Outcome::Wallpaper);
    assert_eq!(alive.get(), 0);
}

#[test]
fn the_last_answer_decides_and_a_release_waits_for_the_ones_in_flight() {
    let alive = Rc::new(Cell::new(0));
    let mut h = held(&alive);
    let t0 = Instant::now();
    let c1 = h.drag_mut().unwrap().moved((150, 100), t0).unwrap();
    h.drag_mut().unwrap().window(c1.serial, win(1, "a", false));
    let c2 = h
        .drag_mut()
        .unwrap()
        .moved((300, 100), t0 + AT_EVERY)
        .unwrap();
    // The button comes up with one request unanswered: the overlay goes, the outcome waits.
    assert_eq!(h.release(t0 + AT_EVERY), None);
    assert_eq!(alive.get(), 0, "the overlay does not wait for anything");
    assert!(h.alive() && !h.holding());
    assert!(
        h.drag_mut().unwrap().poll(t0 + AT_EVERY * 5).is_none(),
        "no `at` after the release"
    );
    h.drag_mut().unwrap().window(c2.serial, win(2, "b", false));
    assert_eq!(
        h.settle(t0 + AT_EVERY * 2),
        Some(Outcome::Drop(win(2, "b", false)))
    );
    assert!(!h.alive());
    // An answer that never comes does not hold the drop for ever.
    let mut h = held(&alive);
    h.drag_mut().unwrap().moved((1, 1), t0).unwrap();
    assert_eq!(h.release(t0), None);
    assert_eq!(h.settle(t0 + Duration::from_millis(100)), None);
    assert_eq!(h.settle(t0 + SETTLE_WITHIN), Some(Outcome::Wallpaper));
    assert_eq!(alive.get(), 0);
}

#[test]
fn cancel_error_and_lock_each_destroy_the_overlay() {
    for why in [Why::Cancelled, Why::Error, Why::Locked] {
        let alive = Rc::new(Cell::new(0));
        let mut h = held(&alive);
        h.drag_mut().unwrap().moved((5, 5), Instant::now()).unwrap();
        assert_eq!(h.end(why), Outcome::Cancel(why));
        assert_eq!(alive.get(), 0, "{why:?}");
        assert!(!h.alive() && !h.holding());
    }
    // A lock the compositor reports mid-drag ends it through `none`.
    let alive = Rc::new(Cell::new(0));
    let mut h = held(&alive);
    let c = h.drag_mut().unwrap().moved((5, 5), Instant::now()).unwrap();
    let why = h.drag_mut().unwrap().none(c.serial, true);
    assert_eq!(why, Some(Why::Locked));
    h.end(why.unwrap());
    assert_eq!(alive.get(), 0);
    // And a drag ended twice (an Esc after a release) is harmless.
    h.end(Why::Cancelled);
    assert_eq!(alive.get(), 0);
}

#[test]
fn a_release_just_outside_the_last_answered_window_is_the_wallpaper() {
    // The window is x 100..500, y 50..350. The halo last showed it; the button came up beside it.
    for (at, want_drop) in [
        ((499, 349), true),
        ((500, 200), false),
        ((300, 350), false),
        ((99, 200), false),
        ((300, 49), false),
    ] {
        let alive = Rc::new(Cell::new(0));
        let mut h = held(&alive);
        let t0 = Instant::now();
        let c = h.drag_mut().unwrap().moved((495, 345), t0).unwrap();
        h.drag_mut()
            .unwrap()
            .window(c.serial, win(7, "notes", false));
        // The release comes inside one interval of the last `at`: nothing new is sent.
        assert!(h
            .drag_mut()
            .unwrap()
            .moved(at, t0 + Duration::from_millis(5))
            .is_none());
        let out = h.release(t0 + Duration::from_millis(6)).unwrap();
        let want = if want_drop {
            Outcome::Drop(win(7, "notes", false))
        } else {
            Outcome::Wallpaper
        };
        assert_eq!(out, want, "{at:?}");
    }
}

#[test]
fn a_release_inside_the_window_but_far_from_the_answered_point_is_the_wallpaper() {
    let t0 = Instant::now();
    let alive = Rc::new(Cell::new(0));
    for (at, want_drop) in [((300, 208), true), ((300, 209), false), ((400, 200), false)] {
        let mut h = held(&alive);
        let c = h.drag_mut().unwrap().moved((300, 200), t0).unwrap();
        h.drag_mut()
            .unwrap()
            .window(c.serial, win(7, "notes", false));
        h.drag_mut()
            .unwrap()
            .moved(at, t0 + Duration::from_millis(5));
        let out = h.release(t0 + Duration::from_millis(6)).unwrap();
        let want = if want_drop {
            Outcome::Drop(win(7, "notes", false))
        } else {
            Outcome::Wallpaper
        };
        assert_eq!(out, want, "{at:?}");
    }
}

#[test]
fn an_answer_from_an_earlier_drag_neither_settles_nor_sets_the_hover() {
    let t0 = Instant::now();
    let mut old = Drag::new((0, 0));
    let stale = old.moved((200, 100), t0).unwrap();
    let mut d = Drag::new((0, 0));
    let mine = d.moved((200, 100), t0).unwrap();
    assert_ne!(
        stale.serial, mine.serial,
        "serials carry the drag's generation"
    );
    // The earlier drag's answer arrives late.
    d.window(stale.serial, win(9, "old", false));
    assert_eq!(d.hover, Hover::Nothing);
    assert!(!d.settled(t0), "this drag's own answer is still out");
    assert_eq!(d.none(stale.serial, true), None, "not even a lock");
    // An answer this drag never asked for, and a focused-style serial, are ignored too.
    d.window(mine.serial + 1, win(9, "old", false));
    d.window(7, win(9, "old", false));
    assert_eq!(d.hover, Hover::Nothing);
    d.window(mine.serial, win(1, "new", false));
    assert_eq!(d.hover, Hover::Window(win(1, "new", false)));
    assert!(d.settled(t0));
}

#[test]
fn settling_waits_for_the_answer_to_the_last_request_not_a_count() {
    let t0 = Instant::now();
    let mut d = Drag::new((0, 0));
    let a = d.moved((101, 51), t0).unwrap();
    let b = d.moved((102, 52), t0 + AT_EVERY).unwrap();
    d.window(a.serial, win(1, "a", false));
    assert!(!d.settled(t0), "the last one is not in");
    d.window(b.serial, win(2, "b", false));
    assert!(d.settled(t0));
    // An older answer arriving after a newer one does not undo it.
    d.window(a.serial, win(1, "a", false));
    assert_eq!(d.hover, Hover::Window(win(2, "b", false)));
}

#[test]
fn a_held_drag_with_no_pointer_events_ends_at_the_ceiling() {
    let alive = Rc::new(Cell::new(0));
    let mut h = held(&alive);
    let t0 = Instant::now();
    h.drag_mut().unwrap().touch(t0);
    assert!(!h.stuck(t0 + HELD_CEILING - Duration::from_millis(1)));
    // Any pointer event starts it again.
    h.drag_mut().unwrap().touch(t0 + Duration::from_secs(3));
    assert!(!h.stuck(t0 + HELD_CEILING));
    assert!(h.stuck(t0 + Duration::from_secs(3) + HELD_CEILING));
    assert_eq!(h.end(Why::Error), Outcome::Cancel(Why::Error));
    assert_eq!(alive.get(), 0);
    // A released drag is waiting for answers, not held: the ceiling is not its business.
    let mut h = held(&alive);
    h.drag_mut().unwrap().moved((1, 1), t0).unwrap();
    h.release(t0);
    assert!(!h.stuck(t0 + HELD_CEILING * 2));
}

#[test]
fn dropping_the_holder_drops_the_overlay() {
    let alive = Rc::new(Cell::new(0));
    let h = held(&alive);
    drop(h);
    assert_eq!(alive.get(), 0);
}

#[test]
fn an_answer_for_a_point_outside_the_named_window_shows_no_halo() {
    // The window is x 100..500, y 50..350; labwc names it for points in its invisible margin.
    for (at, halo) in [
        ((60, 200), false),
        ((99, 200), false),
        ((300, 351), false),
        ((100, 50), true),
        ((300, 200), true),
    ] {
        let mut d = Drag::new((10, 10));
        let c = d.moved(at, Instant::now()).unwrap();
        d.window(c.serial, win(7, "notes", false));
        let want = if halo {
            Hover::Window(win(7, "notes", false))
        } else {
            Hover::Nothing
        };
        assert_eq!(d.hover, want, "{at:?}");
        assert_eq!(d.hover.label().is_some(), halo, "{at:?}");
    }
    // A private window named from outside its rectangle is not shown as private either.
    let mut d = Drag::new((10, 10));
    let c = d.moved((60, 200), Instant::now()).unwrap();
    d.window(c.serial, win(7, "notes", true));
    assert_eq!(d.hover, Hover::Nothing);
}

#[test]
fn a_not_physical_answer_ends_a_held_drag_and_never_names_a_window() {
    let alive = Rc::new(Cell::new(0));
    let mut h = held(&alive);
    let t0 = Instant::now();
    let c = h.drag_mut().unwrap().moved((200, 100), t0).unwrap();
    let why = h.drag_mut().unwrap().not_physical(c.serial);
    assert_eq!(why, Some(Why::NotPhysical));
    assert_eq!(h.end(why.unwrap()), Outcome::Cancel(Why::NotPhysical));
    assert_eq!(alive.get(), 0);
    assert!(!h.alive());
}

#[test]
fn a_drop_after_a_not_physical_answer_is_that_line_not_the_wallpaper_or_a_window() {
    let alive = Rc::new(Cell::new(0));
    let mut h = held(&alive);
    let t0 = Instant::now();
    let c1 = h.drag_mut().unwrap().moved((200, 100), t0).unwrap();
    h.drag_mut()
        .unwrap()
        .window(c1.serial, win(7, "notes", false));
    let c2 = h
        .drag_mut()
        .unwrap()
        .moved((210, 100), t0 + AT_EVERY)
        .unwrap();
    // Released with the refusal still in flight: the drop waits for it, then says why.
    assert_eq!(h.release(t0 + AT_EVERY), None);
    assert_eq!(h.drag_mut().unwrap().not_physical(c2.serial), None);
    assert_eq!(h.settle(t0 + AT_EVERY), Some(Outcome::NotPhysical));
    assert_eq!(alive.get(), 0);
    // Even a window answered after the refusal (a later serial) is not a drop.
    let mut h = held(&alive);
    let c1 = h.drag_mut().unwrap().moved((200, 100), t0).unwrap();
    h.drag_mut().unwrap().not_physical(c1.serial);
    h.drag_mut()
        .unwrap()
        .window(c1.serial, win(7, "notes", false));
    assert_eq!(h.release(t0), Some(Outcome::NotPhysical));
}

#[test]
fn a_stale_or_foreign_not_physical_answer_changes_nothing() {
    let alive = Rc::new(Cell::new(0));
    let mut h = held(&alive);
    let t0 = Instant::now();
    let c = h.drag_mut().unwrap().moved((200, 100), t0).unwrap();
    assert_eq!(
        h.drag_mut().unwrap().not_physical(c.serial | 0x40_0000),
        None
    );
    assert_eq!(
        h.drag_mut().unwrap().not_physical(c.serial ^ 0x0100_0000),
        None
    );
    h.drag_mut().unwrap().none(c.serial, false);
    assert_eq!(h.release(t0), Some(Outcome::Wallpaper));
}

#[test]
fn the_remote_desktop_line_says_what_the_issue_decided() {
    assert_eq!(
        NOT_PHYSICAL_LINE,
        "I can't look over remote desktop yet. I only follow this computer's own mouse and keyboard, so nothing else can point for you."
    );
}
