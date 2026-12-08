//! The actions of the desktop's own small screens, attached together. Moved out of `control.rs`
//! unchanged (S7), which only shrinks: each line is the same call it was there, in the same order.

use yantrik_app_runtime::control::App as ControlSurface;

use crate::App;

pub fn actions(surface: ControlSurface, ui: &App) -> ControlSurface {
    // "Prepare for me": set_prepare_for_me, sensitive. See `control_prepare`.
    let surface = crate::control_prepare::actions(surface, ui);
    // The desktop's theme: set_theme. See `control_theme`.
    let surface = crate::control_theme::actions(surface, ui);
    // The desktop's icons: desktop_place and desktop_archive, both sensitive. See `control_bench`.
    let surface = crate::control_bench::actions(surface, ui);
    // The network mark's popover as data: set_wifi, disconnect_network, connect_wifi. See
    // `control_network`, which also says why no action there takes a password.
    let surface = crate::control_network::actions(surface, ui);
    // The "Wi-Fi disconnected" notification's two buttons: reconnect_wifi, choose_wifi_network.
    let surface = crate::control_wifi_reconnect::actions(surface, ui);
    // Suspend, hibernate, log out, restart and shut down: the power popover's acts, graded.
    let surface = crate::control_power::actions(surface, ui);
    surface
}
