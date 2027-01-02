// NOTE: Crate-level allow(unused) works around rustc 1.93.1 ICE in early_lint_checks.
// The ICE is triggered by the lint emission formatter (StyledBuffer::replace panic).
// Remove once rustc is updated past 1.93.1.
#![allow(unused)]

//! Yantrik OS — AI-native desktop shell.
//!
//! The desktop's primary interface. Embeds CompanionService in-process
//! on a worker thread, renders via Slint on the main thread.
//!
//! Layout: boot animation → desktop (particle field, orb, Intent Lens).
//! The Intent Lens is the primary interaction — search, ask, launch, control.
//!
//! Modules:
//! - app_context:    Shared state bundle (AppContext) + initialization
//! - wire:           Callback wiring registry (one sub-module per concern)
//! - streaming:      Shared token streaming helper
//! - lens:           Intent Lens query routing, NL→tool matching, action resolution
//! - cards:          Whisper Card lifecycle (add, dismiss, auto-expire, sync to UI)
//! - focus:          Focus mode countdown timer
//! - notifications:  Notification store + Slint sync helpers
//! - onboarding:     First-boot marker + guided results
//! - system_context: System snapshot formatting, event→memory, config loading
//! - bridge:         Crossbeam companion bridge (send messages, query memory)
//! - features:       Proactive features (ResourceGuardian, ProcessSentinel, etc.)
//! - voice:          Voice input via Whisper
//!
//! Usage:
//!   yantrik-ui [config.yaml]

use std::path::PathBuf;
use yantrik_companion::CompanionConfig;

mod accounts;
// Which model is answering a mind, said once for the panel, the bubble, the Lens and describe (#1114).
mod answering;
// The AI accounts the person added and their models (#673): Settings, the picker, the gateway.
mod ai_accounts;
// The local model gateway on 127.0.0.1:7460, which forwards a mind's calls to those accounts.
mod gateway;
mod home_folders;
mod unasked;
// The one picker for every mind, in the ask bar and the mind panel (#673).
mod picker;
mod activity_feed;
/// Every agent — one conversation with one mind — and its session, drawn by the Agents screen.
mod agents;
mod ambient;
mod app_context;
mod approvals;
// The one list of invisible characters lives in its own crate; the shell reads it as `crate::invisible`.
use yantrik_invisible as invisible;
mod approval_wording;
mod approval_display;
mod plain_ask;
mod plain_calendar;
mod plain_move;
mod approval_answer;
mod audit_store;
mod control_gate_audit;
mod control_world_time;
mod unasked_audit;
#[cfg(test)]
mod approval_command_card_tests;
mod approval_bounds;
mod approval_whole;
mod asked_as;
mod egress_line;
// NOTE: #[allow(dead_code)] required to avoid rustc 1.93.1 ICE in check_mod_deathness.
#[allow(dead_code)]
mod appearance;
mod apps;
mod bridge;
mod brief_tick;
mod mail_judge_shell;
mod mail_tick;
mod worker_guard;
/// Who is actually on the socket, as far as the kernel and `/proc` can say. See issue #43.
mod caller_identity;
mod companion_rpc;
mod credential_door;
mod control;
mod control_approvals;
mod control_overlays;
mod control_settings;
mod control_switcher;
mod alt_tab;
/// The Bench: the desktop's icons, where the person put them (#1030).
mod bench;
mod window_name;
mod power_status;
mod control_network;
mod caller_class;
mod control_wifi_reconnect;
mod control_location;
mod control_research;
mod control_web;
mod control_web_search;
mod control_add_provider;
mod agent_asks;
mod web_turn;
mod web_place;
mod web_send;
mod control_mail;
mod control_questions;
mod control_power;
mod control_harness_model;
mod control_installer;
mod control_installer_consent;
mod control_installer_target;
mod control_levels;
mod control_levels_actions;
mod control_mail_sense;
mod control_prepare;
mod control_door;
mod control_theme;
/// The desktop's icons on the control surface: desktop_place, desktop_archive (#1030).
mod control_bench;
mod boot_key;
mod boot_unlock;
mod installer_medium;
mod installer_rules;
/// A city, a big city or a country typed into the Review's timezone row (#1989).
mod installer_cities;
/// What the first-run screens say about a Wi-Fi chip still waiting for its driver (Mac BCM4331).
mod wifi_note;
mod wifi_heal;
mod wifi_reconnect;
mod control_update;
mod control_files;
mod control_screen;
/// The companion proves itself on request (#1291): the first run's three proofs, askable again.
mod prove;
mod control_prove;
/// Screenshots and screen recording (design/capture-2026-10-15.md); `control_capture` is its
/// surface, `wire::capture_bar` its bar.
mod capture;
mod control_capture;
/// The decision model, asked by the person's own surfaces (the browser's commitment check).
mod control_decide;
/// Private mode: the Mind off and nothing recorded, until the person turns it off.
mod agenda_tick;
mod briefing;
mod private_mode;
/// What the desktop knows about each channel a person can reach it from.
mod channels;
/// What Private mode stops outright: the agents that run as the person, frozen.
mod private_freeze;
/// Where a mind may take the Files screen, and what it may do with the folder there (#443).
mod control_files_create;
mod control_files_mind;
mod control_window_titles;
/// Whether a mind may paste the Files clipboard into the folder on screen (#443).
mod control_files_paste;
/// Agents' commands on the shell's surface: agent_run / agent_job / agent_input / agent_kill.
mod control_agent_late;
mod control_agent_reach;
mod control_agent_terminal;
mod control_workshop;
mod workshop;
mod workshop_export;
mod workshop_move;
mod workshop_out;
mod workshop_play;
/// A recipe on the shell's surface: answer_recipe / pause_recipe / resume_recipe / cancel_recipe.
mod control_recipes;
/// Agents on the shell's surface: new_agent / send_to_agent / stop_agent / read_agent / show_agent.
mod control_agents;
mod control_workroom;
mod control_mind_desk;
// Y Anywhere's ask: Super+Y over a window, answered to yantrik-y alone (`ask_about_window`).
mod control_ask_window;
mod ask_window_reading; mod ask_window_always; mod ask_window_always_ui; mod ask_window_card; mod ask_window_tree;
mod control_ask_window_cancel;
mod control_ask_window_link;
mod control_ask_window_turn;
// The chat in one read, for the Yantrik terminal (`chat_view`).
mod control_chat;
// Which of the person's conversations a bridge's private reads count against (`taint_scope`,
// `taint_mark`), for yos-mcp's taint rule.
mod control_taint_scope;
mod conversation_allow;
// `approvals_test_state`: the one flag of the approvals-off test mode, readable without a taint.
mod control_approvals_test_state;
mod jobs;
mod cards;
mod card_front;
mod card_watch;
mod clipboard;
// NOTE: #[allow(dead_code)] required to avoid rustc 1.93.1 ICE in check_mod_deathness.
// Remove once rustc is updated past the fix.
#[allow(dead_code)]
mod features;
mod filebrowser;
mod fileops;
// What minds this machine could have, before any of them is running.
mod harness_catalogue;
mod harness_request;
mod direct;
mod forward_question;
mod held_question;
mod harness_install;
// Which mind answers for a person who has not chosen one: Yantrik Mind on a new machine, and what they have for everyone else.
mod default_mind;
mod default_mind_now;
mod default_mind_settle;
#[cfg(test)]
mod default_mind_screen_tests;
mod config_store;
mod models;
mod focus;
mod frecency;
mod i18n;
#[allow(dead_code)]
mod mime_dispatch;
mod last_words;
mod lens;
/// The Lens's conversation put back from the saved session when it opens empty (#246).
mod answered_turns;
mod lens_history;
mod lock;
mod lock_wallpaper;
mod memory_grants;
mod markdown;
mod markdown_blocks;
mod markdown_links;
/// What the mind may do without being asked: plan / ask / auto / bypass / bypass_all. See its module doc.
mod marks_held;
mod gateway_turn;
mod mind_mode;
mod mind_mode_words;
#[cfg(test)]
mod mind_mode_set;
mod secret_args;
mod never_ask;
mod taint_ask;
/// The right edge of every screen: the answering mind, what is at work, what it did.
mod mind_panel;
mod mind_panel_room;
mod assistant_words;
mod assistant_words_web;
mod mind_panel_words;
/// A desktop of the mind's own, inside one window: where the apps a mind opens are drawn (#239).
mod mind_desk;
mod mind_identity;
mod mind_view;
mod mind_view_close;
mod mind_view_closed;
mod shell_view;
mod control_files_cursor;
mod control_files_make;
mod control_files_open;
mod control_files_find;
mod control_files_look;
mod mind_view_desk;
mod mind_view_launched;
mod mind_view_show;
mod wlrctl_bounded;
/// Whether the window a launch promised appeared, and where: `open_app`'s answer reads it back.
mod mind_landing;
mod terminal_windows;
mod app_glance;
/// The agent terminal's visible half: a terminal in Mind View showing a mind's commands.
mod mind_agent_terminal;
mod open_url;
mod search_pages;
mod seat;
mod session_lock;
mod session_notice;
mod update_restart;
// The snap layouts: rc.xml's regions and keys, and the window menu, kept in step (tests only).
mod snap_layouts;
// The keyboard cheat sheet (Super+/), generated from rc.xml.
mod cheat_sheet;
// Every key the screens advertise is bound in rc.xml, and every binding names a real action (tests only).
#[cfg(test)]
mod rc_keys;
// The one lock every test that sets HOME holds (tests only).
#[cfg(test)]
mod test_home;
mod notifications;
// The For you inbox: which mind notices show, which toast, and what their one button may open.
mod notice_inbox;
mod attention;
mod one_line;
mod prepare_moment;
mod prepare_work;
mod receipts;
mod resident_host;
mod person_only;
mod reveal;
mod control_receipts;
mod control_reveal;
mod control_desk;
#[cfg(test)]
mod receipts_spend_tests;
#[cfg(test)]
mod mind_mode_make_tests;
#[cfg(test)]
mod bypass_decider_tests;
mod make_words;
mod left_today;
// Where the harness host posts a mind's notice and reads the person's feedback on it.
mod notice_desk;
mod now_line;
mod say_folders;
mod say_lane;
mod setting_places;
mod setting_words;
mod theme_style;
mod question_desk;
// The short "Sent by … · verified" line on a notification card.
mod notification_sender;
// A mind's turn notices: their words, and the run of them that folds into one group.
mod notification_groups;
// A notification's title and body: the first sentence over the whole text, never a cut in two.
mod notification_title;
// The Memory screen's newest memories, by recall's own domain rule.
mod recent_memories;
// The newest memories read from the store directly, never queued behind the companion.
mod memory_reader;
mod onboarding;
mod perception;
mod icons;
mod render_backend;
/// Every recipe the companion holds, as the worker last published them: the Recipes screen,
/// `describe shell` and the mind panel read this and never wait on the worker.
mod recipes;
mod running;
mod streaming;
mod one_pass;
mod at_rest;
mod file_cache;
mod timer_census;
mod surfaces;
mod system_context;
// The taint's scope: one per mind's conversation in the Lens, begun only by the person's +.
mod taint_scope;
mod voice_kind;
mod voice_marks;
mod voice_turns;
mod telegram;
mod terminal;
mod terminal_window;
mod toplevel_stack;
mod window_stack_live;
mod window_ids;
mod toplevel_watch;
// The compositor's window list from the stream `toplevel_watch` follows, for `windows`.
mod live_windows;
mod provider_handoff;
mod provider_live;
mod provider_vault;
mod private_file;
mod programs;
mod runs_on;
mod trail;
mod aloud_kokoro;
mod aloud_memory;
mod aloud_natural;
mod aloud_pick;
mod aloud_shell;
mod aloud_voice;
#[cfg(test)]
mod aloud_kokoro_tests;
#[cfg(test)]
mod aloud_memory_tests;
#[cfg(test)]
mod aloud_natural_tests;
#[cfg(test)]
mod aloud_natural_source_tests;
#[cfg(test)]
mod aloud_pick_tests;
#[cfg(test)]
mod aloud_shell_tests;
// What protects the credential vault on this machine, and the honest answer when nothing does.
mod vault_lane;
mod vault_unlock;
mod asked_kept;
mod talk_request;
mod turn_now;
mod turn_source;
mod when_words;
mod show_turn;
mod control_files_show;
mod voice;
mod dock_model;
mod dock_rects;
// NOTE: #[allow(dead_code)] required to avoid rustc 1.93.1 ICE in check_mod_deathness.
// It guards `windows`, the next line, and only it: a `mod` added between this comment and
// `mod windows;` would take the attribute and leave `windows` bare (#585 B1).
#[allow(dead_code)]
mod windows;
mod wire;

// Slint-generated types live in yantrik-ui-slint (separate crate so that
// Rust-only changes here don't trigger Slint recompilation).
pub use yantrik_ui_slint::*;

fn main() {
    // Before anything else, because `--version` has to work on a machine whose shell will not
    // start. The first argument is otherwise a config path, so this also stops `--version`
    // being read as the name of a config file that does not exist.
    yantrik_version::handle_version_flag("yantrik-ui");
    crate::update_restart::note_start();

    // `yantrik-ui --wire-model <harness>`: an installer's model step (the ISO build, the
    // installer, harnesses/lib/install's `wire_model`). No window, no TTY, one line, an exit code.
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().map(String::as_str) == Some("--wire-model") {
            std::process::exit(wire::harness_provider::wire_model_cli(&args[1..]));
        }
    }

    // Private mode lasts until the person turns it off, so it is read back before the companion,
    // the clipboard watcher or the harness socket can start thinking it is off.
    let private_at_start = private_mode::load();

    // Initialize tracing
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    if private_at_start {
        tracing::warn!("Private mode is on, as the person left it: no mind is listening, nothing is recorded");
    }

    // The shell does not go through the runtime's `init_tracing`, so it installs the same
    // panic hook itself: a panic here becomes a problem record before it becomes a stack trace.
    yantrik_app_runtime::problems::install_panic_hook("yantrik-ui");

    // Load config
    let config_path = std::env::args().nth(1).map(PathBuf::from);
    let config = load_config(config_path.clone());
    // Where the config is: the lane asks it whether an account is set up when a sentence is read, so one added later counts.
    crate::say_lane::config_is_at(config_path.clone());
    yantrik_companion::background_research::init(yantrik_companion::background_research::consent_is_current(config.background_research, config.background_research_offer), config_path.clone());

    // Propagate OAuth credentials from config to env vars (if not already set)
    if let Some(ref id) = config.connectors.google_client_id {
        if std::env::var("GOOGLE_CLIENT_ID").is_err() {
            std::env::set_var("GOOGLE_CLIENT_ID", id);
        }
    }
    if let Some(ref secret) = config.connectors.google_client_secret {
        if std::env::var("GOOGLE_CLIENT_SECRET").is_err() {
            std::env::set_var("GOOGLE_CLIENT_SECRET", secret);
        }
    }

    // A browser the companion opens goes where a mind's apps go (#239), not onto the person's
    // display, which is where its tools used to put it unconditionally.
    yantrik_companion::tools::browser::set_display_for_mind(mind_view::display_for_mind);
    // A Mind View an earlier shell left running goes now, not when a mind next opens an app: until
    // then it sits on the desktop as a window nothing tracks.
    mind_view::stop_left_behind();
    // The display the apps will take to be the person's, and the ones that are Mind View's.
    mind_view::record_displays();

    // Pick the renderer before Slint reads SLINT_BACKEND — it only looks once, at App::new().
    // Getting this wrong is not a small penalty: femtovg on a machine with no GPU falls through
    // to llvmpipe and burns ~6 cores, against ~1 for the software rasteriser. See render_backend.
    let renderer = render_backend::select();

    // Create Slint UI
    let ui = App::new().unwrap();

    // Ambient decoration is drawn at the renderer's budget: 60fps on a GPU where frames are
    // nearly free, ~10fps on the software rasteriser where each one is main-thread time. The
    // .slint files scale their phase increments by this, so the motion keeps its speed and only
    // loses smoothness. Measured: drawing this at 60fps on the CPU saturated a core by itself.
    ui.set_ambient_interval_ms(renderer.ambient_interval_ms());
    // What the kit may animate: full on a GPU, small on the CPU renderer (#1618). The person's
    // reduce-motion choice (`wire::motion`, #1724) sets `MotionPrefs.reduced`, which the kit turns
    // into "none"; the compositor reads the same file, so window motion follows it too.
    {
        use slint::ComponentHandle as _;
        ui.global::<MotionPrefs>().set_tier(renderer.motion_tier().into());
        wire::motion::wire(&ui, renderer.motion_tier() == "small");
    }
    tracing::info!(
        renderer = ?renderer,
        ambient_interval_ms = renderer.ambient_interval_ms(),
        "Ambient animation budget set"
    );

    // Start background services.
    //
    // Before the companion rather than after it, which is new. `AppContext::init` below starts
    // the companion on its own worker thread, and one of the first things that thread does is
    // move the calendar events the companion's old tools kept to themselves into
    // calendar-service. That needs a way to start an on-demand service, and this process is the
    // only one that has one — so the manager and the hook come first. Nothing in `init` or in
    // `wire_all` depends on the services being down.
    let service_manager = start_services();
    wire::browser_pipe::note_service_manager(service_manager.clone());

    // Anything in this process that needs an on-demand service can now start it directly.
    //
    // An app is a separate process and asks the shell over `app.act start_service`, which runs
    // on a thread of the IPC server's blocking pool, not this one. The companion is not: it runs
    // on a worker thread here, and that round trip would leave the process only to come back in
    // and queue behind whatever the compositor is doing. The manager is the same one the rail reads, so a service started this
    // way is never described as stopped.
    {
        let starter = service_manager.clone();
        // `start` reaps a child that has exited before it checks for Running (#58), so a
        // service that died is started again rather than reported as up.
        yantrik_ipc_transport::service::set_local_starter(move |id| starter.start(id));
    }

    // Initialize all shared state
    let ctx = app_context::AppContext::init(config, &ui, config_path);

    // Read perception-service into the companion's memory, through the reader's gate: the OS's
    // own processes, low salience and anything over the rate ceiling stay out. The service is
    // started on demand, so most of the time this parks on a retry and costs nothing (#58).
    perception::spawn(ctx.bridge.clone());

    // Wire all callbacks
    wire::wire_all(&ui, &ctx);
    voice::shortcut::listen(&ui);

    // The machine rail lists the services; it needs the manager.
    wire::services::wire(&ui, service_manager.clone());

    // The boot screen's stages, read from the same manager the machine rail reads.
    wire::boot::wire(&ui, &ctx, service_manager.clone());

    // Publish the companion so the apps under apps/ can use it. Without this their AI actions
    // are stubs: the model, the memory and the bond all live in this process.
    companion_rpc::serve(ctx.bridge.handle());

    // The credential door: the mail service keeps its accounts' passwords in this process's vault
    // through it, and not in a file (#538).
    credential_door::serve(&ctx.bridge);

    // Adopt the windows that were already open.
    //
    // The shell learns of a window by starting it, and that knowledge lives in a HashMap in this
    // process — so it is empty every time this process starts. Restart the shell while the
    // compositor keeps running (a crash, an update, `systemctl restart`) and the apps stay on
    // screen while the shell believes nothing is open: `describe shell` answered "0 windows
    // open" with four windows in front of the person reading it, and every dock tile was dark.
    //
    // The compositor is the one thing in the session that outlived us, so it is asked once here,
    // before anything publishes anything. After this the taskbar refresh keeps it current on its
    // own cadence; this call is only about the first answer being right rather than the fourth.
    let adopted = windows::refresh_compositor_windows();
    tracing::info!(count = adopted, "Windows already open when the shell started");

    // And publish the desktop itself, the same way every app does. Without it, "what is on my
    // desktop right now" was answerable only by photographing a status bar we wrote ourselves.
    control::publish(&ui, &ctx, service_manager.clone());

    // Debug: navigate to specific screen on startup via env var
    if let Ok(screen_str) = std::env::var("YANTRIK_START_SCREEN") {
        if let Ok(screen) = screen_str.parse::<i32>() {
            tracing::info!(screen, "Debug: navigating to startup screen");
            ui.set_current_screen(screen);
            ui.invoke_navigate(screen);
        }
    }

    // A desktop that was locked when the last shell ended stays locked, by this shell (#415).
    session_lock::take_over_orphans(&ui);
    // And a desktop that was just booted starts locked behind the account's password (#415).
    session_lock::lock_at_start(&ui, &ctx.bridge);
    // Every sleep locks first, whatever asked for it (#1606).
    session_lock::start_sleep_watch(&ui);

    // Give the shell's shortcut scope the keyboard.
    //
    // Slint delivers a key press to the focused element and walks up from there; with nothing
    // focused there is no chain and the event is dropped before any handler — capture included —
    // is consulted. A shell that has just started and is sitting on the desktop has nothing
    // focused, so the first Ctrl+K after boot would have gone nowhere. See `focus-global-keys`
    // in app.slint.
    ui.invoke_focus_global_keys();

    // The desktop is left by logging out, never by a request to close its window. To the
    // compositor this shell is one ordinary fullscreen window, and labwc's Alt+F4 closes whichever
    // window has focus: after a click on the desktop, the taskbar or the status bar, that is this
    // one. Answered with the default, the window hid, this loop ended and the session went with
    // it — Alt+F4 meant for an app logged the person out (#229). A logout takes the compositor
    // away instead, which ends the loop without asking.
    ui.window().on_close_requested(refuse_close);

    // Run
    tracing::info!("Starting Yantrik OS desktop shell");
    // A logout ends this loop by taking the compositor away, which winit returns as an error. That
    // is an ending, not a crash: the helper logs it and returns, so the shutdown below runs on
    // every ending. Unwrapped, every logout filed a crash record and orphaned agents' commands (#196).
    // `shell-ready`: one stable line, read by scripts/perf-scoreboard.sh for the boot measure (#1600).
    // It means the first pass of the event loop after the window is shown. It is NOT a presented
    // frame: the software renderer has no frame callback to hang one on. A zero-delay timer runs
    // on that first pass.
    slint::Timer::single_shot(std::time::Duration::ZERO, || tracing::info!("shell-ready"));
    // The last save first, then the voice (its programs are ended and waited for), at a clean end and when told to end alike.
    last_words::on_term(|| {
        agents::store().save_last(std::time::Duration::from_secs(2));
        aloud_shell::shutdown();
    });
    yantrik_app_runtime::run_until_closed(&ui, "yantrik-ui");

    // Clean shutdown
    tracing::info!("Yantrik OS shutting down");
    // What changed in the last seconds is not left for the timer: an answer that has just finished is finished in the file, and a New
    // chat pressed just before the power goes holds. The end does not wait for a disk that does not answer for more than three seconds.
    agents::store().save_last(std::time::Duration::from_secs(3));
    // Whatever is being read aloud ends with the shell, after the last save: its programs are ended and waited for, a second at most.
    aloud_shell::shutdown();
    // A harness's held poll must not keep the shell waiting out its 25 seconds (#1615).
    if let Some(host) = wire::harness::host() {
        host.release_held_polls();
    }
    service_manager.stop_all();
    // Agents' commands belong to the shell and go with it: every process group, not one pid.
    control_agent_terminal::shutdown();
}

/// What the shell answers a request to close its window: no. Logged, so a close that was refused
/// can be told from one that never arrived.
fn refuse_close() -> slint::CloseRequestResponse {
    tracing::info!("Refused a request to close the desktop; it closes by logging out (#229)");
    slint::CloseRequestResponse::KeepWindowShown
}

/// Start background services via the ServiceManager.
/// Discovers services from manifests in the services directory, falling back
/// to hardcoded registrations for built-in services.
fn start_services() -> yantrik_shell_core::service_manager::ServiceManager {
    use yantrik_shell_core::service_manager::ServiceManager;

    // Services binary dir: same directory as the main yantrik-ui binary
    let bin_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));

    let mgr = ServiceManager::new(bin_dir.clone());

    // Try manifest-based discovery first (installed services have yantrik.toml)
    let services_dir = bin_dir.join("services");
    if services_dir.is_dir() {
        mgr.scan_and_register(&services_dir);
        tracing::info!(path = %services_dir.display(), "Scanned service manifests");
    }

    // Register built-in services as fallback (for dev builds without manifest dirs)
    mgr.register("weather", "weather-service", true);
    mgr.register("system-monitor", "system-monitor-service", true);
    mgr.register("notes", "notes-service", false);
    mgr.register("notifications", "notifications-service", true);
    mgr.register("calendar", "calendar-service", false);
    mgr.register("network", "network-service", true);
    mgr.register("email", "email-service", false);
    // Reads windows we did not write. Autostarted: it costs nothing when there is no
    // accessibility bus, and connects lazily if one appears later.
    mgr.register("a11y", "a11y-service", true);
    // The browser as an app (#477): the one DevTools client, serving app-browser to `yos web` and
    // every mind's web tools. Autostarted: a socket and a thread while no browser is open, and it
    // connects when one is.
    mgr.register("browser", "yantrik-browser", true);
    // The kernel's periphery. Not autostarted, because it wants CAP_NET_ADMIN and CAP_SYS_ADMIN
    // to open its descriptors and a desktop session cannot grant either: started from here it
    // comes up on PSI alone, which is worth having on request and not worth running all session
    // for nobody. It is still startable through `start_service`, and that is what reaches it —
    // `yos perception`, and so os_perception, asks for it on the first request. Without that the
    // machine rail's "on demand" was a caption on a process nothing anywhere ever ran.
    mgr.register("perception", "perception-service", false);
    // The journal behind it (#705): perception's ring is memory, and an outage upstream of
    // memory was silent because nothing drained it. Autostarted, unlike perception itself — it
    // needs no privilege, and while perception is not running it costs one failed connect per
    // 15 s. It must be up before perception is, or the ring overwrites before anything reads it.
    mgr.register("perception-journal", "perception-journal", true);

    // Start autostart services (best-effort — binary may not exist in dev)
    mgr.start_autostart();

    mgr
}

fn load_config(path: Option<PathBuf>) -> CompanionConfig {
    match path {
        Some(p) => {
            tracing::info!(path = %p.display(), "Loading config");
            CompanionConfig::from_yaml(&p).expect("failed to load config")
        }
        None => {
            tracing::info!("Using default config");
            CompanionConfig::default()
        }
    }
}

#[cfg(test)]
mod close_tests {
    /// Alt+F4 with the shell focused ended the session (#229). The desktop refuses a close, and
    /// the refusal is in place before the loop a close request would end starts running.
    #[test]
    fn the_desktop_refuses_to_be_closed_from_before_it_runs() {
        assert!(matches!(super::refuse_close(), slint::CloseRequestResponse::KeepWindowShown));
        // Split, so this test's own text is not what the search finds.
        let installed = concat!("ui.window().on_close_", "requested(refuse_close);");
        let runs = concat!("yantrik_app_runtime::run_until_", "closed(&ui");
        let source = include_str!("main.rs");
        let installed = source.find(installed).expect("main installs the refusal");
        let runs = source.find(runs).expect("main runs the loop");
        assert!(installed < runs, "the refusal is installed before the loop starts");
    }
}
