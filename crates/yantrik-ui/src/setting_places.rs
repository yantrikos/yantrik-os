//! #1765. One vocabulary for Settings search, the person's instant questions
//! and the shell's read-only places. Only a person can navigate to a hidden one.
use crate::{App, PlaceBox, SettingGuide};
use serde_json::{json, Value};
use slint::winit_030::winit::event::{ElementState, WindowEvent};
use slint::ComponentHandle;
use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};

#[derive(Debug, PartialEq, Eq)]
struct Place {
    id: &'static str,
    target: i32,
    words: &'static [&'static str],
    instruction: &'static str,
}

static PLACES: [Place; 3] = [
    Place {
        id: "shell.set_wallpaper",
        target: 1,
        words: crate::config_store::WALLPAPER_WORDS,
        instruction: "In Settings, under Appearance, pick a wallpaper or use Custom for your own picture.",
    },
    Place {
        id: "shell.set_dark_style.dark",
        target: 2,
        words: crate::config_store::DARK_WORDS,
        instruction: "In Settings, under Appearance, choose Dark to switch to dark mode.",
    },
    Place {
        id: "shell.set_dark_style.light",
        target: 3,
        words: crate::config_store::LIGHT_WORDS,
        instruction: "In Settings, under Appearance, choose Light to switch to light mode.",
    },
];

fn by_id(id: &str) -> Option<&'static Place> {
    PLACES.iter().find(|p| p.id == id)
}

#[derive(Debug, PartialEq, Eq)]
enum Found {
    One(&'static Place),
    Pair,
    Page(i32),
    Pages(i32, i32),
    None,
}

fn lookup(words: &str) -> Found {
    if words.is_empty() {
        return Found::None;
    }
    if let Some(p) = PLACES.iter().find(|p| p.words.contains(&words)) {
        return Found::One(p);
    }
    match words {
        "appearance" | "light or dark" | "dark or light" | "dark or light mode" | "light or dark mode" => Found::Pair,
        _ => match crate::config_store::exact_categories(words).as_slice() {
            [page] => Found::Page(*page),
            [a, b] => Found::Pages(*a, *b),
            _ => Found::None,
        },
    }
}

fn page_choices(a: i32, b: i32) -> &'static str {
    match (a, b) {
        (1, 5) => "Do you mean AI & Intelligence or Privacy & Security?",
        (2, 8) => "Do you mean Desktop or Minds?",
        (5, 6) => "Do you mean Privacy & Security or System?",
        _ => "Which page in Settings do you mean?",
    }
}

fn question(text: &str) -> Option<Found> {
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
    ]
    .iter()
    .find_map(|prefix| lower.strip_prefix(prefix))?;
    for group in [
        &[
            "change ",
            "set ",
            "find ",
            "choose ",
            "turn on ",
            "enable ",
            "switch to ",
            "pick ",
        ][..],
        &["the ", "my "][..],
    ] {
        rest = group.iter().find_map(|word| rest.strip_prefix(word)).unwrap_or(rest);
    }
    // These are useful catalogue aliases but not enough evidence of intent.
    if matches!(rest, "light" | "dark" | "background") {
        return None;
    }
    match lookup(rest) {
        found @ (Found::One(_) | Found::Pair) => Some(found),
        _ => None,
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
    !ui.get_guide_blocked() && !crate::session_lock::lock_asked_or_up() && !crate::private_mode::is_on()
}

fn rect(ui: &App, p: &Place) -> Option<PlaceBox> {
    if !ui.global::<SettingGuide>().get_measured_on_page() {
        return None;
    }
    let layout = ui.global::<SettingGuide>().get_layout();
    let hit = match p.target {
        1 => layout.wallpaper,
        2 => layout.dark,
        3 => layout.light,
        _ => return None,
    };
    visible(&hit, &layout.port, ui.get_guide_clear() && allowed(ui)).then_some(hit)
}

// The shell alone needs the rectangle, window and revision to place the ring.
fn place(ui: &App, p: &Place) -> Value {
    json!({"id":p.id, "words":p.words, "page":"Appearance", "help":p.instruction,
           "visible": rect(ui, p).is_some()})
}

pub fn catalogue(ui: &App) -> Value {
    json!({"places": PLACES.iter().map(|p| place(ui, p)).collect::<Vec<_>>(),
        "other_pages": "Only these settings have targets so far. Use show_where words to check a setting."})
}

fn point(ui: &App, p: &Place, navigate: bool) {
    let guide = ui.global::<SettingGuide>();
    let ticket = guide.get_ticket().wrapping_add(1);
    guide.set_ticket(ticket);
    guide.set_target(p.target);
    guide.set_instruction(if navigate {
        p.instruction.into()
    } else {
        Default::default()
    });
    guide.set_asking(false);
    guide.set_phase(if navigate { 1 } else { 3 });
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
    let words = args["words"].as_str().unwrap_or_default().trim().to_lowercase();
    if !id.is_empty() && !words.is_empty() {
        return Err("Give one place id or search words.".into());
    }
    if !id.is_empty() {
        let p = by_id(id).ok_or("Unknown Settings place id.")?;
        let item = place(ui, p);
        let guide = ui.global::<SettingGuide>();
        // Keep this list explicit. Future sharing, mode or permission controls
        // must never become pointable just by joining the search catalogue.
        let ordinary = matches!(
            p.id,
            "shell.set_wallpaper" | "shell.set_dark_style.dark" | "shell.set_dark_style.light"
        );
        let shown = ordinary && item["visible"] == true && guide.get_target() == 0 && !guide.get_mind_pointed();
        if shown {
            guide.set_mind_pointed(true);
            point(ui, p, false);
        }
        return Ok(json!({"place": item, "pointing": shown}));
    }
    if words.is_empty() {
        return Ok(catalogue(ui));
    }
    Ok(match lookup(&words) {
        Found::One(p) => json!({"status":"matched", "place": place(ui, p)}),
        Found::Pair => json!({"status":"ambiguous", "choices":[PLACES[1].id, PLACES[2].id]}),
        Found::Pages(a, b) => json!({"status":"ambiguous","categories":[a,b],"help": page_choices(a,b)}),
        Found::Page(i) => json!({"status":"no_place_yet", "category":i, "help":crate::config_store::setting_hint(i)}),
        Found::None => json!({"status":"no_match", "meaning":"The index has no match. The setting may still exist."}),
    })
}

/// Already gated by may_ask and reads. A question either ends here or leaves the
/// original sentence untouched for the usual route.
pub fn take(weak: &slint::Weak<App>, words: &str) -> Option<&'static str> {
    let found = question(words)?;
    let ui = weak.upgrade()?;
    Some(match found {
        Found::One(p) => {
            if ui.get_current_screen() == 1 && allowed(&ui) {
                crate::picker::open_settings(&ui, 0);
                point(&ui, p, true);
            }
            p.instruction
        }
        Found::Pair => "In Settings, under Appearance, do you mean Dark or Light?",
        _ => return None,
    })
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
    let weak = ui.as_weak();
    ui.global::<SettingGuide>().on_answer(move |yes| {
        let Some(ui) = weak.upgrade() else { return };
        let g = ui.global::<SettingGuide>();
        let target = g.get_target();
        if !yes || g.get_instruction().is_empty() || !ui.get_guide_clear() || !allowed(&ui) {
            g.invoke_stop();
            return;
        }
        match target {
            1 => {
                g.set_asking(true);
                g.set_instruction("Which picture? Pick a preview or enter the path to your own picture below.".into());
                g.set_phase(1);
            }
            2 | 3 => {
                g.invoke_stop();
                if ui.get_settings_dark_mode() != (target == 2) {
                    ui.invoke_toggle_dark_mode();
                }
            }
            _ => g.invoke_stop(),
        }
    });
}

#[cfg(test)]
#[path = "setting_places_tests.rs"]
mod tests;
