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
