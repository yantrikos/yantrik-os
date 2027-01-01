//! Settings → Phone: what the page shows, and its four presses (#2211). The work is in `phone::door`.
//!
//! Only the person links a phone. There is no action of the shell for it, and each press asks who is
//! calling all the same (`person_only`): a press that came about inside a mind's call is no press.

use std::sync::Arc;

use slint::ComponentHandle;

use crate::app_context::AppContext;
use crate::phone::door::{door, Door, Page};
use crate::{App, PhoneState};

const NOT_YOURS: &str = "Only you can link a phone, with the mouse or a finger. Nothing was changed.";

pub fn wire(ui: &App, ctx: &AppContext) {
    crate::provider_vault::install_for(&ctx.bridge);
    let Some(door) = door() else { return };
    let weak = ui.as_weak();
    door.on_change(move || {
        let weak = weak.clone();
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if let Some(ui) = weak.upgrade() {
                show(&ui);
            }
        });
    });
    let g = ui.global::<PhoneState>();
    let weak = ui.as_weak();
    g.on_connect(move |key| {
        let Some(ui) = weak.upgrade() else { return };
        press(&ui, move |door| door.connect(&key));
        // Out of the window at once: nothing that draws or describes it holds the key.
        ui.global::<PhoneState>().set_key("".into());
    });
    let weak = ui.as_weak();
    g.on_new_code(move || {
        let Some(ui) = weak.upgrade() else { return };
        press(&ui, |door| door.new_code());
    });
    let weak = ui.as_weak();
    g.on_unlink(move || {
        let Some(ui) = weak.upgrade() else { return };
        press(&ui, |door| door.unlink());
    });
    show(ui);
    run(|door| door.resume());
}

fn press(ui: &App, work: impl FnOnce(Arc<Door>) + Send + 'static) {
    if crate::person_only::is_the_person(yantrik_app_runtime::control::agent_is_calling(), &crate::mind_view::requester_now()) {
        run(work);
    } else {
        ui.global::<PhoneState>().set_note(NOT_YOURS.into());
    }
}

/// On a thread of its own: Telegram and the vault may both take their time.
fn run(work: impl FnOnce(Arc<Door>) + Send + 'static) {
    let Some(door) = door() else { return };
    if std::thread::Builder::new().name("phone-page".into()).spawn(move || work(door)).is_err() {
        tracing::error!("no thread for the Phone page");
    }
}

fn show(ui: &App) {
    let Some(door) = door() else { return };
    let (page, note) = door.shown();
    let (name, bot, digits, person) = match page {
        Page::Empty => ("empty", String::new(), String::new(), String::new()),
        Page::Checking => ("checking", String::new(), String::new(), String::new()),
        Page::Code { bot, digits } => ("code", bot, digits, String::new()),
        Page::Ready { bot } => ("ready", bot, String::new(), String::new()),
        Page::Linked { bot, person } => ("linked", bot, String::new(), person),
    };
    let g = ui.global::<PhoneState>();
    g.set_page(name.into());
    g.set_bot(bot.into());
    g.set_digits(digits.into());
    g.set_person(person.into());
    g.set_note(note.into());
}

#[cfg(test)]
mod tests {
    /// The card's buttons answer a pointer and nothing else, and no control surface names one.
    #[test]
    fn no_mind_can_press_a_button_of_the_card() {
        let src = include_str!("../../../yantrik-ui-slint/ui/components/phone_card.slint");
        assert_eq!(src.matches("YButton {").count(), 5);
        assert_eq!(src.matches("pointer-only: true;").count(), 5);
        for banned in ["accessible-action", "forward-focus", ".focus()", "accepted("] {
            assert!(!src.contains(banned), "the card must not use `{banned}`");
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let control = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("control"));
        for path in control.filter(|p| p.is_file()) {
            let text = std::fs::read_to_string(&path).unwrap();
            for word in ["phone::door", "PhoneState", "wire::phone"] {
                assert!(!text.contains(word), "{path:?} reaches the phone's page through `{word}`");
            }
        }
        let wiring = include_str!("phone.rs").split("#[cfg(test)]").next().unwrap();
        assert_eq!(wiring.matches("g.on_").count(), wiring.matches(" press(&ui, ").count(), "every press asks who it is");
    }
}
