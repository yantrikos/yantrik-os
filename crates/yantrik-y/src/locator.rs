//! Bindings for the window locator protocol, generated from the one copy of its XML in
//! packaging/labwc, and the events this client reads from it.

#![allow(
    dead_code,
    unused_imports,
    non_upper_case_globals,
    non_camel_case_types,
    clippy::all
)]

use wayland_client;
use wayland_client::protocol::*;

pub mod __interfaces {
    use wayland_client::protocol::__interfaces::*;
    wayland_scanner::generate_interfaces!(
        "../../packaging/labwc/yantrik-window-locator-unstable-v1.xml"
    );
}
use self::__interfaces::*;
wayland_scanner::generate_client_code!(
    "../../packaging/labwc/yantrik-window-locator-unstable-v1.xml"
);

#[cfg(test)]
mod tests {
    use super::zyantrik_window_locator_v1::{
        EVT_ARMED_OPCODE, EVT_CAPTURE_FAILED_OPCODE, EVT_CLIENT_OPCODE, EVT_NONE_OPCODE,
        EVT_PICTURE_OPCODE, EVT_REFUSED_OPCODE, EVT_WINDOW_OPCODE,
    };

    /// Event opcodes are positional; `since` does not move them. A v1 or v2 peer and a v3 one only
    /// understand each other while the older events keep their numbers, so a new event goes last.
    #[test]
    fn the_older_events_keep_their_opcodes_and_client_is_last() {
        assert_eq!(EVT_WINDOW_OPCODE, 0);
        assert_eq!(EVT_NONE_OPCODE, 1);
        assert_eq!(EVT_PICTURE_OPCODE, 2);
        assert_eq!(EVT_CAPTURE_FAILED_OPCODE, 3);
        assert_eq!(EVT_ARMED_OPCODE, 4);
        assert_eq!(EVT_REFUSED_OPCODE, 5);
        assert_eq!(EVT_CLIENT_OPCODE, 6);
    }
}
