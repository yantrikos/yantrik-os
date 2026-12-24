//! Global push-to-talk uses labwc's private -s connection. No shell IPC method
//! activates voice. A replacement shell without the inherited socket stays local.
use slint::ComponentHandle;
use wayland_client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::wl_registry,
    Connection, Dispatch, QueueHandle,
};

use crate::App;

#[allow(dead_code, unused_imports, non_upper_case_globals, non_camel_case_types, clippy::all)]
mod protocol {
    use wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../packaging/labwc/yantrik-launch-origin-unstable-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("../../packaging/labwc/yantrik-launch-origin-unstable-v1.xml");
}

use protocol::zyantrik_launch_origin_v1::{Event, ZyantrikLaunchOriginV1};

struct Shortcut(slint::Weak<App>);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Shortcut {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {}
}

fn fresh(now: u32, sent: u32) -> bool {
    now.wrapping_sub(sent) <= 750
}

fn recent(sent: u32) -> bool {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: t is writable and CLOCK_MONOTONIC is the clock used in labwc.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) } != 0 {
        return false;
    }
    fresh((t.tv_sec * 1000 + t.tv_nsec / 1_000_000) as u32, sent)
}

impl Dispatch<ZyantrikLaunchOriginV1, ()> for Shortcut {
    fn event(
        state: &mut Self,
        _: &ZyantrikLaunchOriginV1,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Event::Voice { monotonic_ms } = event {
            let ticket = super::Ticket::current();
            if !ticket.valid() || !recent(monotonic_ms) {
                return;
            }
            let weak = state.0.clone();
            let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                if ticket.valid() && recent(monotonic_ms) {
                    if let Some(ui) = weak.upgrade() {
                        if !ui.get_voice_active() {
                            // Only this path says the key was pressed: the Lens's button never does.
                            super::from_shortcut();
                            ui.invoke_voice_hotkey_pressed();
                        }
                    }
                }
            });
        }
    }
}

/// Slint must own the inherited display so labwc recognises its desktop
/// surface (#1790). Listen on a separate queue on that same display.
pub fn listen(ui: &App) {
    use slint::winit_030::{
        winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle},
        WinitWindowAccessor,
    };

    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let Some(ui) = weak.upgrade() else { return };
        let Ok(window) = ui.window().winit_window().await else { return };
        let mut state = Shortcut(weak);
        let _ = std::thread::Builder::new().name("voice-shortcut".into()).spawn(move || {
            let Ok(handle) = window.display_handle() else { return };
            let RawDisplayHandle::Wayland(display) = handle.as_raw() else { return };
            // SAFETY: the captured Arc<Window> keeps winit's connection alive
            // until after the queue, proxies and guest backend have dropped.
            // A guest backend never disconnects the borrowed wl_display.
            let backend = unsafe {
                wayland_backend::client::Backend::from_foreign_display(display.display.as_ptr().cast())
            };
            let conn = Connection::from_backend(backend);
            let Ok((globals, mut queue)) = registry_queue_init::<Shortcut>(&conn) else { return };
            let Ok(_binding) = globals.bind::<ZyantrikLaunchOriginV1, _, _>(&queue.handle(), 2..=2, ()) else {
                tracing::info!("No trusted voice shortcut on this compositor");
                return;
            };
            while queue.blocking_dispatch(&mut state).is_ok() {}
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_events_cannot_start_a_recording() {
        assert!(fresh(100, 90));
        assert!(fresh(5, u32::MAX - 5));
        assert!(!fresh(850, 99));
        assert!(!fresh(100, 101));
    }

    #[test]
    fn voice_is_a_physical_compositor_action_and_has_no_yos_route() {
        let rc = include_str!("../../../../config/labwc/rc.xml");
        let binding = rc.split_once("<keybind key=\"W-S-space\"").unwrap().1
            .split_once("</keybind>").unwrap().0;
        assert!(binding.contains("name=\"YantrikVoice\""));
        assert!(!binding.contains("Execute"));
        let published = crate::control::locked_state_tests::published_actions();
        for name in ["voice", "mic_pressed", "voice_hotkey_pressed", "start_voice", "push_to_talk"] {
            assert!(!published.iter().any(|action| action == name));
        }
        let control = include_str!("../control.rs");
        for method in ["invoke_mic_pressed", "invoke_voice_hotkey_pressed", "voice::Voice"] {
            assert!(!control.contains(method));
        }
    }
}
