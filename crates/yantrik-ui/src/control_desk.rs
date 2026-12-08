//! The actions of the desktop's own small screens, attached together. Moved out of `control.rs`
//! unchanged (S7), which only shrinks. The network mark and the Wi-Fi buttons stay in `control.rs`: tests
//! read their registration there.

use yantrik_app_runtime::control::App as ControlSurface;

use crate::App;

pub fn actions(surface: ControlSurface, ui: &App) -> ControlSurface {
    // "Prepare for me": set_prepare_for_me, sensitive. See `control_prepare`.
    let surface = crate::control_prepare::actions(surface, ui);
    // The desktop's theme: set_theme. See `control_theme`.
    let surface = crate::control_theme::actions(surface, ui);
    // The desktop's icons: desktop_place and desktop_archive, both sensitive. See `control_bench`.
    let surface = crate::control_bench::actions(surface, ui);
    // Suspend, hibernate, log out, restart and shut down: the power popover's acts, graded.
    crate::control_power::actions(surface, ui)
}
