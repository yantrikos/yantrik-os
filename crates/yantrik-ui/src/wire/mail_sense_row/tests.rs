//! What the row hands to Slint, and where it is drawn.

use super::*;

/// 6. The data handed to Slint is made of the view's words and flags, so no address, subject or title can be in it:
/// the view's only inputs are counts, a time and flags (tested where the words are, in `yantrik-shell-core`).
#[test]
fn the_data_handed_to_slint_is_the_views_words() {
    let s = row::Status { switch: row::Switch::On, accounts: Some(2), last_check: Some(10), now: 70, unseen: Some(3), trouble: true, ..row::Status::off() };
    let v = row::view(&s);
    let d = data(&v);
    assert_eq!(d.title.as_str(), "Start work from my mail");
    assert_eq!(d.line.as_str(), "On. Checked 1 minute ago · 2 accounts");
    assert_eq!(d.extra.as_str(), v.extra);
    assert!(d.on && d.enabled && !d.sheet_open);
    for field in [d.title.as_str(), d.line.as_str(), d.extra.as_str(), d.sheet_text.as_str(), d.confirm.as_str(), d.cancel.as_str()] {
        assert!(!field.contains('@'), "an address-shaped word reached the row: {field}");
    }
}

/// The row is drawn only while Settings is on screen, by the sweep Settings already has, and nothing in it
/// starts a timer of its own.
#[test]
fn the_row_is_drawn_by_the_existing_sweep_and_has_no_timer() {
    let src = include_str!("../mail_sense_row.rs").split("#[cfg(test)]").next().unwrap();
    assert!(src.contains("if ui.get_current_screen() != SETTINGS_SCREEN"), "off Settings nothing is read");
    let reads = src.find("let mut s = status();").unwrap();
    assert!(src.find("get_current_screen").unwrap() < reads, "the screen is asked before the state is read");
    for banned in ["Timer", "timer", "interval", "sleep("] {
        assert!(!src.contains(banned), "the row starts its own `{banned}`");
    }
    assert!(include_str!("../initiative.rs").contains("crate::wire::mail_sense_row::refresh(ui);"));
}

/// A sheet is only up for the state it asks about.
#[test]
fn a_sheet_is_closed_when_the_state_moved_under_it() {
    let off = row::Status::off();
    let on = row::Status { switch: row::Switch::On, ..row::Status::off() };
    assert!(sheet_fits(Sheet::TurnOn, &off) && !sheet_fits(Sheet::TurnOn, &on));
    assert!(sheet_fits(Sheet::TurnOff, &on) && !sheet_fits(Sheet::TurnOff, &off));
    assert!(!sheet_fits(Sheet::TurnOn, &row::Status { cleanup_pending: true, ..off.clone() }));
    assert!(sheet_fits(Sheet::TurnOff, &row::Status { readable: false, ..off }), "an unreadable setting can still be turned off");
}
