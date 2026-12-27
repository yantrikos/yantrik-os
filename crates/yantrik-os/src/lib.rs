//! Yantrik OS — system integration layer.
//!
//! Observes the machine via D-Bus, inotify, and sysinfo.
//! Emits `SystemEvent` variants over a crossbeam channel.
//!
//! Zero AI dependencies. This crate knows nothing about LLMs,
//! memory databases, or companions. It just watches the machine.

mod bus;
pub mod events;
pub mod event_bus;
pub mod entity_graph;
pub mod observer;
/// The machine's volume (PipeWire, through wpctl) and its backlight (sysfs): what the shell's sliders read.
pub mod audio;
pub mod backlight;
pub mod capslock;
pub mod latest;

mod battery;
mod battery_sysfs;
pub mod power_profile;
/// What logind offers on this machine (Hibernate), for the power menu.
pub mod login1;
pub mod sleep_lock;
/// logind's `Lock` for this session: the shell locks, as Super+L does (#1958).
pub mod lock_signal;
mod files;
#[cfg(target_os = "linux")]
mod idle;
mod mock;
pub mod network;
pub mod network_model;
mod processes;

pub use events::{BatteryState, FileChangeKind, PowerProfileInfo, ProcessInfo, SystemEvent, SystemSnapshot};
pub use event_bus::{
    CardAction, CommitmentAlertType, EventBus, EventKind, EventLog, EventLogEntry,
    EventSource, EventStats, ToolOutcome, TraceId, YantrikEvent,
};
pub use entity_graph::{EntityGraph, ObjectKind, RelationKind, Relation, UniversalObject};
pub use network_model::{AccessPoint, ConnectRequest, Connectivity, Mark, NetKind, NetState, NetworkSnapshot, WifiSecret};
pub use observer::{SystemObserver, SystemObserverConfig};

/// Whether the compositor is telling the desktop when the person leaves the seat (#412). Without
/// it the auto-lock cannot fire, and the desktop must say so rather than promise it.
pub fn idle_watch_active() -> bool {
    #[cfg(target_os = "linux")]
    {
        idle::watching()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}
