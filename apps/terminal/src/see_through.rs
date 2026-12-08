//! The see-through background (#1578): how much of the panes' ground lets the wallpaper and the
//! windows behind show through, as a person sets it in the More menu and a Mind sets it with
//! `set_opacity`.
//!
//! The setting is a whole percent from [`MIN`] to [`FULL`]. 100 is opaque, exactly as the window
//! always was. The percent is what the person and the Mind read; what the window draws is
//! [`ground_alpha`], which never goes below [`ALPHA_FLOOR`]: the tint in the ground colour that
//! stays behind the text so it reads over a bright wallpaper (measured in its test).

use yantrik_app::effects::Effects;

use crate::answers;
use crate::model::Model;
use crate::Terminal;

/// The least a person or a Mind can ask for, and the opaque setting.
pub const MIN: i64 = 60;
pub const FULL: i64 = 100;

/// The ground's strength at [`MIN`]. At 0.70 the terminal's default text over a white wallpaper
/// is 5.3:1 (the floor the issue asks for is 4.5:1), and no setting can go below it.
pub const ALPHA_FLOOR: f32 = 0.70;

/// The terminal's ground colour, #10171e: a cell with no colour of its own is this, and is drawn
/// as nothing so the ground (opaque or not) shows.
pub const GROUND: (u8, u8, u8) = (16, 23, 30);

pub const MENU_STEPS: i64 = FULL - MIN;

/// The ground's strength for a setting: [`ALPHA_FLOOR`] at [`MIN`], 1.0 at [`FULL`], straight
/// between. Out of range settings are held to the range.
pub fn ground_alpha(percent: i64) -> f32 {
    let p = percent.clamp(MIN, FULL);
    ALPHA_FLOOR + (1.0 - ALPHA_FLOOR) * (p - MIN) as f32 / MENU_STEPS as f32
}

/// Whether a saved setting needs a window the compositor can see through: below 100, yes.
/// Exactly 100 is the window as it always was, on whatever renderer the session chose.
pub fn wants_alpha(percent: i64) -> bool {
    percent < FULL
}

/// Whether the renderer this process runs on gives the compositor alpha. The software renderer
/// does not (its Wayland buffers have no alpha channel).
pub fn backend_has_alpha(backend: &str) -> bool {
    backend != "winit-software"
}

/// What the More menu says under the slider while the window cannot show the setting yet.
pub const NEXT_OPEN: &str = "Takes effect the next time Terminal opens";

/// The note under the slider: only when a setting below 100 is kept and this window, started on
/// the software renderer, cannot draw it. Never a slider that silently does nothing.
pub fn note(percent: i64, alpha_now: bool) -> &'static str {
    if wants_alpha(percent) && !alpha_now { NEXT_OPEN } else { "" }
}

/// What the person reads beside the slider.
pub fn readout(percent: i64) -> String {
    format!("{}%", percent.clamp(MIN, FULL))
}

/// The slider's place for a setting: 0 at [`MIN`].
pub fn step_of(percent: i64) -> i32 {
    (percent.clamp(MIN, FULL) - MIN) as i32
}

/// The setting for the slider's place.
pub fn percent_of(step: i32) -> i64 {
    MIN + i64::from(step).clamp(0, MENU_STEPS)
}

/// Set it. A person's slider cannot leave the range; an action that asks for a number outside
/// it is refused in a sentence, and the window says the same.
pub fn set(m: &mut Model, fx: &mut Effects<Terminal>, percent: Option<i64>) {
    let Some(p) = percent.filter(|p| (MIN..=FULL).contains(p)) else {
        return crate::update::refuse(m, fx, format!("`percent` is how much of the background stays, from {MIN} to {FULL}."));
    };
    if m.see_through != p {
        m.see_through = p;
        fx.changed(crate::model::PART_SEE_THROUGH);
        crate::update::panes::keep(m, fx);
    }
    answers::settle(m, fx, serde_json::json!({ "percent": p }));
}
