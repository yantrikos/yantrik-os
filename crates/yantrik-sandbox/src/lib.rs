//! The parts of a bubblewrap sandbox that every sealed thing on this machine shares: a sealed
//! command in a workshop (`yantrik-agent-terminal`) and an app inside a door (`yantrik-door`).
//!
//! There is one place that says what a sandbox denies, so the two cannot drift apart: a flag
//! added here for one is on for the other. Each caller then adds only what is its own (the one
//! writable folder, the environment, a socket), after [`base_args`].

pub mod bwrap;
pub mod fds;
pub mod seccomp;

pub use bwrap::{base_args, find_tool, find_tool_in, path_str, SYSTEM_PATH, TOOL_DIRS};
pub use fds::{hand_over_fds, mark_cloexec_from, sealing_descriptors, FILTER_FD, REPORT_FD};
