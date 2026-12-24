//! The notifications service's real store, compiled into a test crate beside the real agenda (#1828, round 3).
//!
//! The service is a binary, and a service may not depend on the brain or the companion, so the random walk that
//! needs both lives here and `#[path]`-includes the service's own files (as the other `tests/*-core` crates do).
//! The modules are the service's, byte for byte; only the names the files use for each other (`crate::store`,
//! `crate::notices`, ...) are declared here. Compiled as a library, so their own `#[cfg(test)]` modules are not.
#![allow(dead_code, unused_imports)]

#[path = "../../services/notifications-service/src/archive.rs"]
mod archive;
#[path = "../../services/notifications-service/src/grant.rs"]
mod grant;
#[path = "../../services/notifications-service/src/mail_notice.rs"]
pub mod mail_notice;
#[path = "../../services/notifications-service/src/names.rs"]
mod names;
#[path = "../../services/notifications-service/src/notices.rs"]
mod notices;
#[path = "../../services/notifications-service/src/prepare_notice.rs"]
mod prepare_notice;
#[path = "../../services/notifications-service/src/store.rs"]
pub mod store;
