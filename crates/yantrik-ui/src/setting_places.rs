//! #1765. One vocabulary for Settings search, the person's instant questions
//! and the shell's read-only places. Only a person can navigate to a hidden one.
use crate::{App, PlaceBox, SettingGuide};
use serde_json::{json, Value};
use slint::winit_030::winit::event::{ElementState, WindowEvent};
use slint::ComponentHandle;
use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};

use crate::config_store::setting_index::{numbered, Place, PAGES, PAIRS, PLACES};

fn by_id(id: &str) -> Option<&'static Place> {
    PLACES.iter().find(|p| p.id == id)
}

#[derive(Debug, PartialEq, Eq)]
enum Found {
    One(&'static Place),
    Pair(&'static Place, &'static Place, &'static str),
    None,
}

fn lookup(words: &str) -> Found {
    if let Some((_, a, b, line)) = PAIRS.iter().find(|(names, ..)| names.contains(&words)) {
        if let (Some(a), Some(b)) = (numbered(*a), numbered(*b)) {
            return Found::Pair(a, b, line);
        }
    }
    PLACES
        .iter()
        .find(|p| p.words.contains(&words))
        .map_or(Found::None, Found::One)
}

fn subject(text: &str) -> Option<String> {
    if text.len() > 200 || text.chars().any(char::is_control) {
        return None;
    }
    let lower = text.trim().trim_end_matches(['?', '.', '!']).to_lowercase();
    let mut rest = [
        "where do i ",
        "where can i ",
        "show me where to ",
        "show me where i can ",
        "show me where ",
        "how do i ",
    ]
    .iter()
    .find_map(|prefix| lower.strip_prefix(prefix))?;
    match rest {
        "turn off dark mode" | "disable dark mode" => return Some("light mode".into()),
        "turn off light mode" | "disable light mode" => return Some("dark mode".into()),
        _ => {}
    }
    if let Some(noun) = rest.strip_prefix("make bigger ") {
        return Some(format!(
            "bigger {}",
            noun.strip_prefix("the ").unwrap_or(noun)
        ));
    }
    for group in [
        &[
            "change ",
            "set ",
            "find ",
            "choose ",
            "turn on ",
            "turn off ",
            "disable ",
            "review ",
            "enable ",
            "switch to ",
            "pick ",
            "make ",
            "see ",
            "view ",
            "open ",
            "manage ",
        ][..],
        &["the "][..],
    ] {
        if !matches!(lookup(rest), Found::None) {
            break;
        }
        rest = group
            .iter()
            .find_map(|prefix| rest.strip_prefix(prefix))
            .unwrap_or(rest);
    }
    if matches!(lookup(rest), Found::None) {
        rest = rest.strip_prefix("my ").unwrap_or(rest);
    }
    Some(rest.to_string())
}

fn question(text: &str) -> Option<Found> {
    let words = subject(text)?;
    // A sidebar substring, another app's control, or a bare noun with
    // everyday meanings isn't enough to take a turn away from the mind.
    if matches!(
        words.as_str(),
        "light" | "dark" | "background" | "agent" | "name"
            | "lock" | "usage" | "subscriptions" | "username" | "history" | "storage" | "login"
    ) {
        return None;
    }
    match lookup(&words) {
        Found::None => None,
        found => Some(found),
    }
}

// Compare complete words. "ip" inside "recipe" is not the IP address.
fn mentions_settings(words: &str) -> bool {
    let padded = format!(" {} ", words.replace(|c: char| !c.is_alphanumeric(), " "));
    let mentions = |name: &str| {
        let name = name.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " ");
        padded.contains(&format!(" {name} "))
    };
    ["settings", "desktop", "computer"].into_iter().any(mentions)
        || PAGES.into_iter().any(mentions)
        || PLACES.iter().any(|p| {
            mentions(p.name) || p.words.iter().any(|&word| word != "about" && mentions(word))
        })
        || PAIRS.iter().any(|(words, ..)| words.iter().copied().any(mentions))
}

/// A note from the desktop for this turn alone, never part of the person's words.
pub fn directory(text: &str, typed: bool) -> Option<String> {
    if !typed || question(text).is_some() || !mentions_settings(&subject(text)?) {
        return None;
    }
    let mut note = String::from("From the Yantrik desktop for this turn only. Settings by page (availability varies by device).");
    for (i, page) in PAGES.iter().enumerate() {
        let names: Vec<_> = PLACES.iter().filter(|p| p.page == i as i32).map(|p| p.name).collect();
        note.push_str(&format!("\n{page} - {}", names.join(", ")));
    }
    Some(note)
}

pub fn with_directory(context: String, text: &str, typed: bool) -> String {
    match directory(text, typed) {
        Some(note) => crate::briefing::with_note(&context, &note),
        None => context,
    }
}

fn visible(hit: &PlaceBox, port: &PlaceBox, clear: bool) -> bool {
    clear
        && hit.w > 0.
        && hit.h > 0.
        && hit.x >= port.x
        && hit.y >= port.y
        && hit.x + hit.w <= port.x + port.w
        && hit.y + hit.h <= port.y + port.h
}

fn allowed(ui: &App) -> bool {
    !ui.get_guide_blocked()
        && !crate::session_lock::lock_asked_or_up()
        && !crate::private_mode::is_on()
}

// Positive allowlist. A new index entry, a grant, mode or sharing choice
// has no bounds by default, for the person's question as well as a mind.
fn bounds(target: i32, layout: &crate::PlaceLayout) -> Option<PlaceBox> {
    Some(match target {
        1 => layout.wallpaper.clone(),
        2 => layout.dark.clone(),
        3 => layout.light.clone(),
        4 => layout.text_size.clone(),
        5 => layout.accent.clone(),
        6 => layout.themes.clone(),
        7 => layout.resolution.clone(),
        10 => layout.provider.clone(),
        11 => layout.refresh.clone(),
        12 => layout.user.clone(),
        13 => layout.companion.clone(),
        14 => layout.history.clone(),
        15 => layout.personality.clone(),
        16 => layout.memory.clone(),
        31 => layout.personalize.clone(),
        32 => layout.find.clone(),
        40 => layout.connection.clone(),
        41 => layout.ip.clone(),
        42 => layout.network.clone(),
        50 => layout.account.clone(),
        52 => layout.providers.clone(),
        53 => layout.minds.clone(),
        70 => layout.version.clone(),
        71 => layout.display.clone(),
        72 => layout.monitor.clone(),
        73 => layout.notifications.clone(),
        74 => layout.about.clone(),
        80 => layout.skills.clone(),
        92 => layout.hours.clone(),
        _ => return None,
    })
}

fn rect(ui: &App, p: &Place) -> Option<PlaceBox> {
    let g = ui.global::<SettingGuide>();
    let layout = g.get_layout();
    if !g.get_measured_on_page() || ui.get_settings_category() != p.page || layout.page != p.page {
        return None;
    }
    let hit = bounds(p.target, &layout)?;
    visible(&hit, &layout.port, ui.get_guide_clear() && allowed(ui)).then_some(hit)
}

// The shell alone needs the rectangle, window and revision to place the ring.
fn place(ui: &App, p: &Place) -> Value {
    json!({"id":p.id, "words":p.words, "page":PAGES[p.page as usize], "name":p.name, "help":p.instruction,
           "visible": rect(ui, p).is_some()})
}

pub fn catalogue() -> Value {
    json!({"places": PLACES.iter().map(|p| json!({"id":p.id, "name":p.name})).collect::<Vec<_>>()})
}

// A program may never borrow the desktop's outline to ask for a key or sign-in.
// Add Provider (10) and Add account (50) are for the person's own question only.
fn program_can_point(target: i32) -> bool {
    matches!(target, 1..=7 | 11..=16 | 31 | 32 | 40..=42 | 52 | 53 | 70..=74 | 80 | 92)
}

fn point(ui: &App, p: &Place, navigate: bool) {
    point_after_raise(ui, p, navigate, None);
}

fn point_after_raise(ui: &App, p: &Place, navigate: bool, before: Option<u64>) {
    let guide = ui.global::<SettingGuide>();
    guide.set_ticket(guide.get_ticket().wrapping_add(1));
    guide.invoke_stop();
    guide.set_page(p.page);
    guide.set_target(p.target);
    // Only a person's question can offer an ordinary action. A program
    // request never creates a button, even for an already visible place.
    guide.set_has_action(navigate && matches!(p.target, 1..=6 | 11 | 14..=16 | 31 | 42 | 52 | 53 | 72..=74));
    guide.set_instruction(if navigate {
        p.instruction.into()
    } else {
        Default::default()
    });
    guide.set_asking(false);
    if bounds(p.target, &Default::default()).is_none() {
        return;
    }
    if navigate {
        let weak = ui.as_weak();
        let waiting = std::cell::Cell::new(before);
        guide.on_lit(move || {
            let Some(ui) = weak.upgrade() else { return };
            if let Some(before) = waiting.take() {
                wait_for_front(&ui, before);
            } else {
                start_clock(&ui);
            }
        });
        guide.set_phase(1);
    } else {
        guide.set_phase(3);
        start_clock(ui);
    }
}

// A successful raise hands off a request. The stream confirms it. Both
// callbacks stop on input, a replaced guide or the other callback winning.
fn wait_for_front(ui: &App, before: u64) {
    let ticket = ui.global::<SettingGuide>().get_ticket();
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_secs(2), move || {
        if let Some(ui) = weak.upgrade() {
            let g = ui.global::<SettingGuide>();
            if g.get_ticket() == ticket && g.get_phase() == 3 {
                start_clock(&ui);
            }
        }
    });
    check_front(ui, ticket, before);
}

fn check_front(ui: &App, ticket: i32, before: u64) {
    let g = ui.global::<SettingGuide>();
    if g.get_ticket() != ticket || g.get_phase() != 3 {
        return;
    }
    if crate::toplevel_watch::shell_reports() != before {
        start_clock(ui);
        return;
    }
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(50), move || {
        if let Some(ui) = weak.upgrade() {
            check_front(&ui, ticket, before);
        }
    });
}

// Start the eight seconds after scroll and layout, when there is a ring to see.
fn start_clock(ui: &App) {
    let guide = ui.global::<SettingGuide>();
    let ticket = guide.get_ticket().wrapping_add(1);
    guide.set_ticket(ticket);
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_secs(8), move || {
        if let Some(ui) = weak.upgrade() {
            let g = ui.global::<SettingGuide>();
            if g.get_ticket() == ticket {
                g.invoke_unlight();
            }
        }
    });
}

/// A mind may point at a currently visible control only (#1033). No click,
/// navigation, focus, scrolling, unconstrained label or user-supplied coordinates.
pub fn actions(surface: ControlSurface, ui: &App) -> ControlSurface {
    let weak = ui.as_weak();
    surface.action(Action::new("show_where", "Find a Settings control by words, list places with no args, or point to a visible one by id. Changes no setting.")
        .risk("safe")
        .arg(Param::text("id").describe("A published Settings place id").optional())
        .arg(Param::text("words").describe("Look up a setting such as wallpaper").optional()),
        move |args| {
            let ui = weak.upgrade().ok_or("Settings is unavailable.")?;
            show_where(&ui, args)
        })
}

fn show_where(ui: &App, args: &Value) -> Result<Value, String> {
    let id = args["id"].as_str().unwrap_or_default();
    let words = args["words"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !id.is_empty() && !words.is_empty() {
        return Err("Give one place id or search words.".into());
    }
    if !id.is_empty() {
        let p = by_id(id).ok_or("Unknown Settings place id.")?;
        let item = place(ui, p);
        let guide = ui.global::<SettingGuide>();
        let shown = program_can_point(p.target) && item["visible"] == true && guide.get_target() == 0 && !guide.get_mind_pointed();
        if shown {
            guide.set_mind_pointed(true);
            point(ui, p, false);
        }
        return Ok(json!({"place": item, "pointing": shown}));
    }
    if words.is_empty() {
        return Ok(catalogue());
    }
    Ok(match lookup(&words) {
        Found::One(p) => json!({"status":"matched", "place": place(ui, p)}),
        Found::Pair(a, b, line) => {
            json!({"status":"ambiguous", "choices":[a.id, b.id], "help":line})
        }
        Found::None => {
            json!({"status":"no_match", "meaning":"The index has no match. The setting may still exist."})
        }
    })
}

/// Already gated by may_ask and reads. A question either ends here or leaves the
/// original sentence untouched for the usual route.
pub fn take(weak: &slint::Weak<App>, words: &str) -> Option<&'static str> {
    take_with_raise(weak, words, || crate::windows::raise_shell_as_stack().is_ok())
}

fn take_with_raise(
    weak: &slint::Weak<App>,
    words: &str,
    raise: impl FnOnce() -> bool,
) -> Option<&'static str> {
    let found = question(words)?;
    let ui = weak.upgrade()?;
    let navigate = matches!(ui.get_current_screen(), 1 | 7)
        && !ui.get_guide_interrupted()
        && !crate::session_lock::lock_asked_or_up()
        && !crate::private_mode::is_on();
    let page = match &found {
        Found::One(p) | Found::Pair(p, ..) => p.page,
        Found::None => return None,
    };
    let mut before = None;
    let navigate = navigate && bring_forward(&ui, page, || {
        before = Some(crate::toplevel_watch::shell_reports());
        raise()
    });
    match found {
        Found::One(p) => {
            if navigate {
                point_after_raise(&ui, p, true, before);
            }
            Some(p.instruction)
        }
        Found::Pair(a, b, line) => {
            if navigate {
                let g = ui.global::<SettingGuide>();
                g.invoke_stop();
                g.set_page(a.page);
                g.set_target(a.target);
                g.set_alternative(b.target);
                g.set_first(a.name.into());
                g.set_second(b.name.into());
                g.set_instruction(line.into());
            }
            Some(line)
        }
        Found::None => None,
    }
}

// An already open Settings can be put away in the dock. Give the stack
// the choice before closing chat so it cannot hand the keys back over it.
fn bring_forward(ui: &App, page: i32, raise: impl FnOnce() -> bool) -> bool {
    let behind = crate::wire::open_screens::current().iter().any(|s| s.screen == 7 && !s.front);
    if ui.get_app_window_in_front() || behind || crate::window_stack_live::chat_beside_app() {
        if !raise() {
            return false;
        }
        ui.set_app_window_in_front(false);
    }
    crate::window_stack_live::screen_brought_forward(7);
    crate::picker::open_settings(ui, page);
    crate::wire::dock_live::changed();
    ui.get_guide_clear() && allowed(ui)
}

/// Observe events before delivery. A press clears the light but keeps the answer
/// buttons alive until Slint has delivered that same press to them.
pub fn window_event(ui: &App, event: &WindowEvent) {
    let guide = ui.global::<SettingGuide>();
    match event {
        WindowEvent::Focused(active) => {
            guide.set_focused(*active);
            if !active {
                guide.invoke_invalidate();
            }
        }
        WindowEvent::Occluded(covered) => {
            guide.set_occluded(*covered);
            if *covered {
                guide.invoke_invalidate();
            }
        }
        WindowEvent::MouseInput { state, .. } => input(ui, *state),
        WindowEvent::KeyboardInput {
            event,
            is_synthetic: false,
            ..
        } if !event.repeat => input(ui, event.state),
        WindowEvent::Touch(t) if t.phase == slint::winit_030::winit::event::TouchPhase::Started => {
            input(ui, ElementState::Pressed)
        }
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => guide.invoke_moved(),
        WindowEvent::MouseWheel { .. } => {
            guide.set_mind_pointed(false);
            guide.invoke_moved();
        }
        _ => {}
    }
}

fn input(ui: &App, state: ElementState) {
    if state != ElementState::Pressed {
        return;
    }
    let guide = ui.global::<SettingGuide>();
    guide.set_mind_pointed(false);
    guide.invoke_unlight();
}

pub fn wire(ui: &App) {
    let guide = ui.global::<SettingGuide>();
    guide.on_locate(|target, layout| bounds(target, &layout).unwrap_or_default());
    let weak = ui.as_weak();
    guide.on_choose(move |second| {
        let Some(ui) = weak.upgrade() else { return };
        let g = ui.global::<SettingGuide>();
        if !ui.get_guide_clear() || !allowed(&ui) || g.get_alternative() == 0 {
            g.invoke_stop();
            return;
        }
        let Some(p) = numbered(if second {
            g.get_alternative()
        } else {
            g.get_target()
        }) else {
            return;
        };
        ui.set_settings_category(p.page);
        point(&ui, p, true);
    });
    let weak = ui.as_weak();
    ui.global::<SettingGuide>().on_answer(move |yes| {
        let Some(ui) = weak.upgrade() else { return };
        let g = ui.global::<SettingGuide>();
        let target = g.get_target();
        if !yes
            || !g.get_has_action()
            || g.get_alternative() != 0
            || g.get_instruction().is_empty()
            || !ui.get_guide_clear()
            || !allowed(&ui)
        {
            g.invoke_stop();
            return;
        }
        match target {
            1 => {
                g.set_asking(true);
                g.set_instruction(
                    "Which picture? Pick a preview or enter the path to your own picture below."
                        .into(),
                );
                g.set_phase(1);
            }
            2 | 3 => {
                g.invoke_stop();
                if ui.get_settings_dark_mode() != (target == 2) {
                    ui.invoke_toggle_dark_mode();
                }
            }
            4..=6 => {
                g.set_asking(true);
                g.set_instruction(match target {
                    4 => "Which size? Choose a percentage in Text size.",
                    5 => "Which color? Choose an accent swatch.",
                    _ => "Which theme? Choose a preview.",
                }.into());
                g.set_phase(1);
            }
            // The same callbacks as the actual buttons. Do not guess a
            // setting value or turn the question into a general tool call.
            _ => {
                let visible = numbered(target).and_then(|p| rect(&ui, p)).is_some();
                g.invoke_stop();
                if !visible { return; }
                match target {
                    11 => ui.invoke_refresh_models(),
                    31 => ui.set_settings_category(0),
                    42 => ui.invoke_launch_app("network".into()),
                    52 => ui.set_settings_category(1),
                    53 => ui.set_settings_category(8),
                    14..=16 | 72..=74 => {
                        let screen = match target {
                            14 => 4, 15 => 5, 16 => 6, 72 => 10, 73 => 9, _ => 16,
                        };
                        ui.set_current_screen(screen);
                        ui.invoke_navigate(screen);
                    }
                    _ => {}
                }
            }
        }
    });
}

#[cfg(test)]
#[path = "setting_places_tests.rs"]
mod tests;
