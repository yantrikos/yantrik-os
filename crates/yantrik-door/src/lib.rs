//! A door: a small, separate room made of copies.
//!
//! The person hands a few of their files to a door. The door copies them, starts a compositor of
//! its own (drawn inside one window on the person's desktop, the way Mind View is) and runs apps
//! on the copies inside a bubblewrap sandbox that can reach the copies, the door's own runtime
//! directory and the door's own display, and nothing else. The person's files are never opened by
//! an app, and nothing an app does reaches the person's session. This is slice 1 of the Doors
//! epic (#1443, #1444): the frozen start, the sealed apps, and the leak test that proves the
//! separation. Slice 2 (#1448) is the one way out: [`changes`] splits a work copy into hunks,
//! [`import`] brings one home, [`receipt`] records it. The shell's door window is a later slice.
//!
//! # The leak paths, and where each is closed
//!
//! | path | closed by |
//! |------|-----------|
//! | the person's files | [`freeze`] copies them first; [`seal`] mounts only the copies |
//! | the network | `--unshare-all` in [`yantrik_sandbox::base_args`], never `--share-net` |
//! | the person's runtime dir (control sockets, the outer display, the bus) | not mounted; the door's `run/` stands in its place |
//! | the instance lock and the control sockets | `XDG_RUNTIME_DIR` is the door's `run/` ([`seal::INNER_RUN`]) |
//! | a second compositor or display | only the door's one nested socket is bound ([`seal`]) |
//! | `bwrap` missing | [`launch::open`] refuses before any copy is made or process started |

pub mod beneath;
pub mod changes;
pub mod freeze;
pub mod import;
mod import_write;
pub mod launch;
pub mod manifest;
pub mod receipt;
pub mod seal;

pub use freeze::{Door, Refusal};
pub use manifest::{Entry, Manifest};
