//! The two ends of a plain move question that are not drawing (#2166): the calendar is asked when the request comes in, and again at the
//! press, each time off the thread that draws.
use crate::App;

/// A card was raised: a move of an event asks the calendar about it, once, on a thread of its own.
pub(crate) fn asked(card: &str, app: &str, action: &str, event: &str) {
    if app == "calendar" && action == "update_event" && !event.is_empty() {
        crate::plain_calendar::ask(card, event);
    }
}

/// A press on a card that was drawn with a plain question about an event: the calendar is asked again off this thread, and `then` is
/// called on the UI thread with whether the event is what the question said. Returns whether the press was taken; any other card is
/// pressed as it always was.
pub(crate) fn held(ui: &slint::Weak<App>, card: &str, then: fn(&App, &str, bool)) -> bool {
    let Some(event) = crate::plain_event::to_compare(card) else { return false };
    let (ui, card) = (ui.clone(), card.to_string());
    let spawned = std::thread::Builder::new().name("yos-approval-press".into()).spawn({
        let (ui, card) = (ui.clone(), card.clone());
        move || {
            let now = crate::plain_calendar::fetch(&event);
            let _ = ui.upgrade_in_event_loop(move |ui| {
                let same = crate::plain_event::same_at_press(&card, now);
                then(&ui, &card, same);
            });
        }
    });
    // No thread to compare on: the press is not taken, and the card is answered as before.
    spawned.is_ok()
}
