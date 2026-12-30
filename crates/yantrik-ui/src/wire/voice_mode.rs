//! The Lens microphone and shell shortcut share the same push-to-talk path.
//! No context ticker or resident audio thread is needed between requests.

use slint::ComponentHandle;

use crate::app_context::AppContext;
use crate::voice::{self, Voice};
use crate::App;

pub fn wire(ui: &App, ctx: &AppContext) {
    let voice = Voice::default();
    let weak = ui.as_weak();
    let config = ctx.voice_config.clone();
    let language = ctx.i18n.clone();
    let press = move || {
        if let Some(ui) = weak.upgrade() {
            voice.press(&ui, &config, language.locale());
        }
    };
    ui.on_mic_pressed(press.clone());
    ui.on_voice_hotkey_pressed(press);
    let weak = ui.as_weak();
    ui.on_cancel_voice(move || {
        if let Some(ui) = weak.upgrade() {
            voice::cancel(&ui);
        }
    });
}
