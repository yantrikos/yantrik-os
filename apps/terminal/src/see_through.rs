//! The see-through background (#1578, #1660): the Terminal's use of the framework's setting
//! (`yantrik_app::see_through`: the percent, the curve, the slider, the note, the cost line, the
//! files), which every app of the framework has. What is the Terminal's own: its ground colour,
//! its range (it backs the text of its rows, so it offers all of it), the setting in its model and
//! its settings file, and `set_opacity`.

use yantrik_app::effects::Effects;
pub use yantrik_app::see_through::{backing_alpha_u8, FULL, LOWEST as MIN};

use crate::answers;
use crate::model::Model;
use crate::Terminal;

/// The terminal's ground colour, #10171e: a cell with no colour of its own is this, and is drawn
/// as nothing (or, under text, as the backing) so the window's ground shows.
pub const GROUND: (u8, u8, u8) = (16, 23, 30);

/// The note under the slider, for `describe`.
pub fn note(percent: i64, alpha_now: bool) -> String {
    yantrik_app::see_through::note(percent, alpha_now, "Terminal")
}

/// Set it. A person's slider cannot leave the range; an action that asks for a number outside it
/// is refused in a sentence, and the window says the same. The window follows the model
/// (`App::see_through_in_model`), and the framework keeps it beside the settings.
pub fn set(m: &mut Model, fx: &mut Effects<Terminal>, percent: Option<i64>) {
    let Some(p) = percent.filter(|p| (MIN..=FULL).contains(p)) else {
        return crate::update::refuse(m, fx, format!("`percent` is how much of the background stays, from {MIN} to {FULL}."));
    };
    if m.see_through != p {
        m.see_through = p;
        m.see_through_default = None;
        fx.changed(crate::model::PART_SEE_THROUGH);
        crate::update::panes::keep(m, fx);
    }
    answers::settle(m, fx, serde_json::json!({ "percent": p }));
}
