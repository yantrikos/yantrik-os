//! Global push-to-talk uses labwc's private -s connection. No shell IPC method
//! activates voice. A replacement shell without the inherited socket stays local.
use slint::ComponentHandle;
use wayland_client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::wl_registry,
    Connection, Dispatch, QueueHandle,
};

use crate::App;

mod hold;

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
use yantrik_say::heard::Key;

struct Shortcut(slint::Weak<App>);

// Same authenticated startup connection, shared by the voice and placement requests.
static PLACEMENT: std::sync::Mutex<Option<(Connection, ZyantrikLaunchOriginV1)>> = std::sync::Mutex::new(None);

/// Only the private connection can focus the shell without covering its neighbour.
pub(crate) fn focus_chat() -> bool {
    if !crate::window_stack_live::chat_beside_app() {
        return false;
    }
    if let Some((conn, shell)) = PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        shell.focus_chat();
        return conn.flush().is_ok();
    }
    false
}

/// Older compositors use the ordinary raise, without moving the front window.
pub(crate) fn open_chat(right: i32) -> bool {
    use wayland_client::Proxy;
    if let Some((conn, shell)) = PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if shell.version() >= 7 {
            shell.open_chat(right);
            return conn.flush().is_ok();
        }
    }
    false
}

/// Version 5 keeps the original placement until close. Never send a newer opcode to it.
pub(crate) fn chat_inset(right: i32) {
    use wayland_client::Proxy;
    if let Some((conn, shell)) = PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if shell.version() >= 6 {
            shell.chat_inset(right);
            let _ = conn.flush();
        }
    }
}

pub(crate) fn beside_chat(id: &str, right: i32) -> bool {
    if let Some((conn, shell)) = PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        shell.beside_chat(id.to_string(), right);
        let _ = conn.flush();
        return true;
    }
    false
}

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

/// How late an event may be and still open the microphone.
const LATE_MS: u32 = 750;

fn within(now: u32, sent: u32, limit: u32) -> bool {
    now.wrapping_sub(sent) <= limit
}

fn recent(sent: u32) -> bool {
    younger_than(sent, LATE_MS)
}

fn younger_than(sent: u32, limit: u32) -> bool {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: t is writable and CLOCK_MONOTONIC is the clock used in labwc.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) } != 0 {
        return false;
    }
    within((t.tv_sec * 1000 + t.tv_nsec / 1_000_000) as u32, sent, limit)
}

/// A press of the key becomes listening, as the microphone button does. One place, for the one event of version 2
/// and for the start of a hold or a tap of version 3. `key` is what the shell knows of the key as this listening
/// begins: `Down` for a hold, `Unseen` for anything that listens until it hears quiet.
fn press(weak: &slint::Weak<App>, key: Key) {
    if let Some(ui) = weak.upgrade() {
        if !ui.get_voice_active() {
            // Only this path says the key was pressed: the Lens's button never does.
            super::from_shortcut(key);
            ui.invoke_voice_hotkey_pressed();
        } else if key == Key::Down && ui.get_voice_state() == super::TRANSCRIBING {
            // They are about to say a sentence nobody hears: tell them, once per hold, where they see it.
            super::come_forward();
            crate::streaming::say(weak, None, "desktop", "I’m still writing down the last one. Hold the key again in a moment.");
        }
    }
}

thread_local! {
    /// What the key is doing now. Only the UI thread touches it: every event is posted there, in the order
    /// labwc sent them.
    static HOLD: std::cell::Cell<hold::Hold> = const { std::cell::Cell::new(hold::Hold::Idle) };
}

/// Runs on the UI thread. The meaning of a sequence is `hold::step`; this only does what it says.
fn apply(weak: &slint::Weak<App>, ticket: super::Ticket, input: hold::Input) {
    let act = HOLD.with(|cell| {
        let (next, act) = hold::step(cell.get(), input);
        cell.set(next);
        act
    });
    match act {
        hold::Do::Nothing => {}
        hold::Do::Wait => {
            if let hold::Input::Down { at } = input {
                wait_for_hold(weak.clone(), ticket, at);
            }
        }
        hold::Do::Start { held: true } => press(weak, Key::Down),
        hold::Do::Start { held: false } => press(weak, Key::Unseen),
        hold::Do::End { held_ms } => super::key_released(held_ms),
    }
}

/// One short-lived thread per hold, only while a key is down (nothing waits at rest): after `TAP_MS` it says
/// the key is still down as far as it knows, and the decision is made on the UI thread.
fn wait_for_hold(weak: slint::Weak<App>, ticket: super::Ticket, since: u32) {
    let _ = std::thread::Builder::new().name("voice-hold".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(hold::TAP_MS.into()));
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            let input = if ticket.valid() {
                hold::Input::Waited { since, may_start: younger_than(since, hold::TAP_MS + LATE_MS) }
            } else {
                hold::Input::Lost { since }
            };
            apply(&weak, ticket, input);
        });
    });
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
        match event {
            // Version 2: one event, at the release.
            Event::Voice { monotonic_ms } => {
                let ticket = super::Ticket::current();
                if !ticket.valid() || !recent(monotonic_ms) {
                    return;
                }
                let weak = state.0.clone();
                let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                    if ticket.valid() && recent(monotonic_ms) {
                        press(&weak, Key::Unseen);
                    }
                });
            }
            // Version 3: the down is dropped when stale or when the shell cannot listen now; the up never is,
            // because it is what ends a hold. A late one only starts nothing.
            Event::VoiceDown { monotonic_ms } => {
                let ticket = super::Ticket::current();
                if !ticket.valid() || !recent(monotonic_ms) {
                    return;
                }
                let weak = state.0.clone();
                let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                    if ticket.valid() && recent(monotonic_ms) {
                        apply(&weak, ticket, hold::Input::Down { at: monotonic_ms });
                    }
                });
            }
            Event::VoiceUp { monotonic_ms } => {
                let ticket = super::Ticket::current();
                let weak = state.0.clone();
                let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                    let may_start = ticket.valid() && recent(monotonic_ms);
                    apply(&weak, ticket, hold::Input::Up { at: monotonic_ms, may_start });
                });
            }
            _ => {}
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
            use wayland_client::Proxy;
            let Ok(binding) = globals.bind::<ZyantrikLaunchOriginV1, _, _>(&queue.handle(), 2..=7, ()) else {
                tracing::info!("No trusted voice shortcut on this compositor");
                return;
            };
            // Release the borrowed display before the captured window, even on unwind.
            struct Registration;
            impl Drop for Registration {
                fn drop(&mut self) {
                    *PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()) = None;
                }
            }
            let _registration = (binding.version() >= 5).then(|| {
                *PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()) = Some((conn.clone(), binding.clone()));
                Registration
            });
            while queue.blocking_dispatch(&mut state).is_ok() {}
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_events_cannot_start_a_recording() {
        assert!(within(100, 90, LATE_MS));
        assert!(within(5, u32::MAX - 5, LATE_MS));
        assert!(!within(850, 99, LATE_MS));
        assert!(!within(100, 101, LATE_MS));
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

    /// Version 3 says when the key goes down and when it comes up, each with its time, and the shell binds 2 to 7 so a
    /// compositor of version 2 still gives it the one event.
    #[test]
    fn version_three_carries_the_key_going_down_and_up() {
        let xml = include_str!("../../../../packaging/labwc/yantrik-launch-origin-unstable-v1.xml");
        assert!(xml.contains("<interface name=\"zyantrik_launch_origin_v1\" version=\"7\">"));
        assert!(xml.contains("<request name=\"beside_chat\" since=\"4\">"));
        assert!(xml.contains("<request name=\"focus_chat\" since=\"5\">"));
        assert!(include_str!("shortcut.rs").split("mod tests {").next().unwrap().contains("binding.version() >= 5"));
        assert!(xml.contains("<request name=\"chat_inset\" since=\"6\">"));
        assert!(xml.contains("<request name=\"open_chat\" since=\"7\">"));
        for event in ["voice_down", "voice_up"] {
            let body = xml.split_once(&format!("<event name=\"{event}\" since=\"3\">")).unwrap().1
                .split_once("</event>").unwrap().0;
            assert!(body.contains("name=\"monotonic_ms\" type=\"uint\""));
        }
        assert!(xml.contains("<event name=\"voice\" since=\"2\">"));
        let src = include_str!("shortcut.rs").split("
mod tests {").next().unwrap();
        assert!(src.contains("2..=7, ()"));
    }

    /// The up always reaches `hold::step`, which ends a hold with it. Its age and the lock only decide whether it
    /// may start anything (`hold::tests::nothing_starts_late`).
    #[test]
    fn an_up_is_never_dropped_for_being_stale() {
        let src = include_str!("shortcut.rs").split("
mod tests {").next().unwrap();
        let up = src.split_once("Event::VoiceUp {").unwrap().1.split_once("_ => {}").unwrap().0;
        assert!(!up.contains("return") && !up.contains("if "));
        assert!(up.contains("let may_start = ticket.valid() && recent(monotonic_ms);"));
    }
}
