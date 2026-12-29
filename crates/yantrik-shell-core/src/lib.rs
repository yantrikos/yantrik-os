//! Yantrik Shell Core — app registry, screen routing, .desktop file scanning.
//!
//! Pure Rust, no Slint dependency. Provides the shell's understanding of
//! installed applications, built-in apps, and screen ID routing.

pub mod agent_open;
pub mod app_service;
pub mod apps;
pub mod framework;
pub mod listing;
pub mod office;
pub mod screens;
pub mod search;
pub mod seats;
pub mod service_manager;
pub mod show_app;
pub mod show_browser;
pub mod page_reach;
pub mod show_file;
pub mod window_stack;
pub mod mail_sense_row;
