//! Wire modules — callback wiring registry.
//!
//! Each sub-module has a `pub fn wire(ui: &App, ctx: &AppContext)` function
//! that registers Slint callbacks for one concern.
//!
//! To add a new feature: create a new file, add `mod` + one `wire()` call here.
//! main.rs stays untouched.

mod about;
/// The volume slider and the machine's real volume (PipeWire).
pub mod audio;
/// The brightness slider and the machine's real backlight.
pub mod backlight;
/// The volume / brightness / mic / Caps Lock display: what it says (the pill is the kit's YOsd).
pub mod osd;
// The Agents screen and every agent popped out into its own window.
pub mod agents;
#[cfg(test)]
mod lens_card_layout;
pub mod lens_work;
pub mod lens_steps;
pub mod lens_deeds;
pub mod lens_timeline;
pub mod lens_stopped;
pub mod lens_retry;
pub mod lens_queue;
pub mod lens_stop;
pub mod lens_composer;
pub mod step_words;
pub mod wait_words;
pub mod agents_workroom;
/// The attention snapshot's feeders: each source read on its own, then folded (#1708).
pub mod attention;
mod brand;
pub mod agents_working;
mod run_heading;
pub mod runs_on_card;
// The Recipes screen: every recipe as its stages, live.
pub mod recipes;
mod app_grid;
/// The launcher's search and its Running section.
pub mod launcher;
pub mod dep_check;
pub(crate) mod callbacks;
mod call_retry;
/// How long the Memory screen waits before it says the memories are busy.
mod memory_wait;
mod memory_rows;
pub(crate) mod files;
/// Where Files lands, and what it says, when a folder cannot be opened.
mod files_gone;
/// Launching the app the one MIME rule picked: double-click, "Open with" and `files_open`
/// all run their decision through here (#233).
pub mod open_with;
pub(crate) mod chat;
mod lens_provider;
mod clipboard;
pub(crate) mod shell_overlays;
mod cheat_sheet;
pub mod network;
pub mod wifi_reconnect;
pub mod dock;
/// A launch by name for an app already open on the desktop raises its window instead.
pub(crate) mod already_open;
pub(crate) mod browser_launch;
pub(crate) mod browser_offer;
pub(crate) mod browser_peer;
pub(crate) mod browser_holder;
pub(crate) mod browser_pipe;
/// The grounded dock's buttons and window list, published from the window list.
pub mod dock_bar;
/// The dock kept as current as the compositor's window stream (#1423).
pub mod dock_live;
pub mod open_screens;
pub mod harness;
mod harness_choice;
mod first_party_claim;
pub mod i18n;
mod lens;
mod reply_actions;
mod navigate;
pub mod notifications;
// The Lens's For you inbox of mind notices, their toasts and their one button.
pub mod for_you;
pub mod app_act;
#[cfg(test)]
mod press_scan;
pub mod meeting_brief;
pub mod meeting_brief_notice;
pub mod meeting_brief_press;
// Settings → Minds → Initiative.
pub mod initiative;
pub mod mail_sense_row;
pub mod research;
mod power;
pub mod screenshot;
pub mod capture_bar;
pub mod settings;
pub mod motion;
pub mod theme;
pub mod theme_files;
mod system_poll;
mod system_status;
mod timers;
pub(crate) mod bridge;
pub(crate) mod today;
pub mod toast;
mod voice_mode;
pub mod apt;
pub mod flatpak;
pub mod package_manager;
pub mod skill_store;
pub mod device_dashboard;
pub mod permission_dashboard;
pub mod problem_report;
pub mod version;
pub mod ai_assist;
pub mod ai_onboarding;
pub mod onboarding;
pub mod onboarding_proofs;
pub mod onboarding_nearby;
pub mod ai_provider;
pub mod ai_status;
#[cfg(test)]
mod ai_page_truth;
pub mod harness_provider;
pub mod provider_catalogue;
pub mod provider_models;
pub mod provider_panel;
pub mod decision_model;
pub mod boot;
pub mod location;
pub mod pins;
mod morning_brief;
mod window_switcher;
/// The taskbar's corner button, Super+D and `show_desktop`: every window away, then back (#241).
pub mod show_desktop;
pub mod entity_bridge;
pub mod app_framework;
pub mod app_service;
pub mod cross_app;
pub mod universal_actions;
pub mod command_palette;
pub mod installer;
pub mod installer_boot;
pub mod installer_disk;
pub mod installer_partition;
pub mod installer_probe;
pub mod installer_light;
pub mod installer_locale;
pub mod installer_home;
pub mod installer_ownership;
pub mod installer_unlock;
mod installer_unpack;
pub mod wifi_driver;
pub mod login;
pub mod minds_panel;
pub mod services;
pub mod vault;
pub mod free_ai;
/// Settings → AI & Intelligence → AI accounts: every account and its models (#673).
pub mod ai_accounts_card;
pub mod web_search;
pub mod phone;

use crate::app_context::AppContext;
use crate::App;
use slint::ComponentHandle;

/// Wire all Slint callbacks. Called once from main().
pub fn wire_all(ui: &App, ctx: &AppContext) {
    dep_check::log_dep_summary();
    crate::at_rest::install(ui);
    i18n::wire(ui, ctx);
    timers::wire(ui, ctx);
    chat::wire(ui, ctx);
    lens_retry::wire(ui);
    harness::wire(ui, ctx);
    clipboard::wire(ui, ctx);
    shell_overlays::wire(ui, ctx);
    cheat_sheet::wire(ui);
    crate::power_status::wire(ui);
    // The network mark and its popover, and the one reading every surface shows of the network.
    network::wire(ui);
    // The Wi-Fi tile's press, the notice a drop raises, and the rejoin-by-itself after one.
    wifi_reconnect::wire(ui);
    lens::wire(ui, ctx);
    reply_actions::wire(ui);
    lens_deeds::wire(ui);
    navigate::wire(ui, ctx);
    // The letter on the tile of an app there is no art and no theme icon for (AppTile).
    ui.global::<crate::AppInitial>().on_of(|id| yantrik_ui_kit::app_tile::initial(&id).into());
    // The logo of a mind, agent, provider or vendor (YBrandMark, #1744/#1745): one lookup per kind
    // of surface, from our registry, never by anything a harness announces.
    brand::wire(ui);
    dock::wire(ui, ctx);
    power::wire(ui, ctx);
    audio::wire(ui, ctx);
    backlight::wire(ui, ctx);
    app_grid::wire(ui, ctx);
    window_switcher::wire(ui, ctx);
    crate::control_switcher::wire(ui);
    show_desktop::wire(ui);
    // Hold Y: the dock's gold Y held dims every window of ours but what Y made (S7).
    crate::reveal::wire(ui);
    // The desktop's icons (#1030).
    crate::bench::wire(ui, ctx);
    voice_mode::wire(ui, ctx);
    settings::wire(ui, ctx);
    system_poll::wire(ui, ctx);
    dock_live::wire(ui, ctx);
    package_manager::wire(ui, ctx);
    screenshot::wire(ui, ctx);
    // The capture bar, the red dot's click, and any recording a previous shell left running.
    capture_bar::wire(ui);
    // Owns the notification centre, the toasts and the poll of the one store. `toast` is the
    // drawing half and has no `wire` of its own any more.
    notifications::wire(ui, ctx);
    // The one-time copy of the old workshops folder, and the notice that says where they went.
    crate::workshop_move::at_start();
    for_you::wire(ui);
    meeting_brief::wire(ui, ctx);
    initiative::wire(ui);
    research::wire(ui);
    mail_sense_row::wire(ui);
    skill_store::wire(ui, ctx);
    device_dashboard::wire(ui, ctx);
    permission_dashboard::wire(ui, ctx);
    problem_report::wire(ui, ctx);
    agents::wire(ui, ctx);
    agents_working::wire(ui);
    // After `harness` and `agents`: the panel reads the host and the Agents store they set up.
    crate::mind_panel::wire(ui);
    // The Minds panel under the mind chip: the person's accounts and what each has left.
    minds_panel::wire(ui, ctx);
    recipes::wire(ui, ctx);
    about::wire(ui, ctx);
    version::wire(ui, ctx);
    morning_brief::wire(ui, ctx);
    command_palette::wire(ui, ctx);
    cross_app::wire(ui, ctx);
    ai_onboarding::wire(ui, ctx);
    onboarding::wire(ui, ctx);
    ai_provider::wire(ui, ctx);
    decision_model::wire(ui, ctx);
    free_ai::wire(ui, ctx);
    // After `free_ai`, whose choices say which free tiers are switched on.
    ai_accounts_card::wire(ui, ctx);
    web_search::wire(ui);
    phone::wire(ui, ctx);
    // The model gateway reads that catalogue at each call; it listens from here on.
    crate::gateway::start(ctx.bridge.clone());
    // The picker reads the catalogue, the minds and the gateway's calls: after all three.
    crate::picker::wire(ui, ctx);
    installer::wire(ui, ctx);
    // The Mac BCM4331's driver, fetched once online: what the first-run screens say meanwhile.
    wifi_driver::wire(ui, ctx);
    login::wire(ui, ctx);
    // After `login`, which is the other place a secret reaches the vault, and before `callbacks`,
    // which owns the lock screen that closes it.
    vault::wire(ui, ctx);
    callbacks::wire(ui, ctx);

    // Last, and on a thread of its own. It must come after `settings::wire`, which is what
    // publishes the live settings this reads and writes; and it touches the network, so nothing
    // above it should have to wait for it.
    location::detect_in_background();
}
