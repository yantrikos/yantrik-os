//! The look on the shell's control surface: what `describe shell` says under `theme`, `set_theme`,
//! which takes every choice of Settings, Appearance and goes through the same function
//! (`appearance::change`), and `set_dark_style`, the Quick Settings tile's and the page's Light,
//! Dark and Automatic.
//!
//! `sensitive`: a theme changes how the whole desktop looks and rewrites files outside the shell
//! (labwc's theme, the terminal's colours, GTK's scheme). The person can put it back with a click,
//! but a mind that repaints their desktop unasked is exactly the kind of thing their grade is
//! for.
//!
//! The answer is a reading, not the request: the theme the shell now has, from the same property
//! the page reads. The files on the machine are written on a worker after the answer
//! (labwc is asked to reload there, with a timeout), and the answer says so.
//!
//! `set_dark_style` is `sensitive`: it flips the appearance the tile flips, through the same
//! callback (`toggle-dark-mode`, wired in `appearance`), which saves it, so it is still in force
//! after a restart. That is the #48 rule (docs/app-control.md) `set_theme` and
//! `set_do_not_disturb` are graded by. `describe shell` reports the mode under
//! `settings.dark`. Named for the tile ("Dark style"), not `set_dark_mode`: an action whose name
//! says "mode" reads as a change to what a mind may do, and control_approvals' guard holds that
//! name for `set_mind_mode` alone.

use serde_json::{json, Value};
use slint::ComponentHandle;
use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};

use yantrik_app_runtime::see_through;
use yantrik_app_runtime::theme::{looks, IconStyle};

use crate::appearance::{self, Mode};
use crate::App;

pub fn actions(surface: ControlSurface, ui: &App) -> ControlSurface {
    let weak = ui.as_weak();
    let dark_weak = ui.as_weak();
    surface.action(
        Action::new(
            "set_theme",
            "Change how the desktop and every open app look, as Settings, Appearance does. `theme` is one of the eight looks, an id \
             from `describe shell` under `theme.themes` (dusk, midnight, forest, ember, berry, graphite, silver, sand; the last two \
             are light). The others change one thing on the look in use: `accent` and `window_colour` (#RRGGBB, or `own` for the \
             look's own), `solid_percent` (80 to 100, how solid windows are), `icons`, `keep_wallpaper` (false: a look brings its \
             own picture) and `match_wallpaper` (true: takes both colours from the wallpaper). Give at least one. Answers with \
             what is in use now.",
        )
        .risk("sensitive")
        .arg(Param::text("theme").describe("The look's id, e.g. dusk or silver").optional())
        .arg(Param::text("accent").describe("#RRGGBB, or `own`").optional())
        .arg(Param::text("window_colour").describe("#RRGGBB, or `own`").optional())
        .arg(Param::integer("solid_percent").describe("80 to 100").optional())
        .arg(Param::text("icons").describe("colour, one-tone or accent").optional())
        .arg(Param::flag("keep_wallpaper").describe("Whether a look leaves the wallpaper alone").optional())
        .arg(Param::flag("match_wallpaper").describe("true: colours from the wallpaper").optional()),
        move |args| {
            let ui = weak.upgrade().ok_or_else(|| "the shell is gone".to_string())?;
            let wanted = Wanted::read(args)?;
            if wanted.match_wallpaper {
                appearance::match_wallpaper(&ui)?;
            }
            appearance::change(&ui, |kept, day| wanted.put(kept, day))?;
            Ok(answer(&ui))
        },
    )
    .action(
        Action::new(
            "set_dark_style",
            "Switch the desktop between light and dark, as the Dark style tile in Quick Settings and Settings → Appearance do; \
             the look used last of that kind comes back. `automatic` true follows the sun instead. Give one of the two. Answers \
             with the mode now in use, which `describe shell` reports under `settings.dark`.",
        )
        .risk("sensitive")
        .arg(Param::flag("dark").describe("true for dark, false for light").optional())
        .arg(Param::flag("automatic").describe("true: light by day, dark by night").optional()),
        move |args| {
            let ui = dark_weak.upgrade().ok_or_else(|| "the shell is gone".to_string())?;
            let was = ui.get_settings_dark_mode();
            if args["automatic"].as_bool() == Some(true) {
                appearance::change(&ui, |kept, day| kept.set_mode(Mode::Auto, day))?;
                let now = ui.get_settings_dark_mode();
                return Ok(json!({ "dark": now, "changed": was != now, "automatic": true }));
            }
            let dark = args["dark"].as_bool().ok_or("`dark` must be true or false")?;
            // The tile's own callback, so the flag, the palette and the saved setting move
            // together exactly as a click moves them. It toggles, so it is pressed only when the
            // mode is not already the one asked for.
            if was != dark {
                ui.invoke_toggle_dark_mode();
            }
            let now = ui.get_settings_dark_mode();
            Ok(json!({ "dark": now, "changed": was != now }))
        },
    )
}

/// What a call of `set_theme` asks for, read and refused before anything changes.
#[derive(Default)]
struct Wanted {
    theme: Option<&'static looks::Theme>,
    accent: Option<String>,
    window: Option<String>,
    solid: Option<i64>,
    icons: Option<IconStyle>,
    keep_wallpaper: Option<bool>,
    match_wallpaper: bool,
}

impl Wanted {
    fn read(args: &Value) -> Result<Self, String> {
        let text = |name: &str| args[name].as_str().map(str::trim).filter(|t| !t.is_empty());
        let colour = |name: &str| match text(name) {
            None => Ok(None),
            Some(own) if own.eq_ignore_ascii_case("own") => Ok(Some(String::new())),
            Some(hex) => looks::rgb(hex).map(|_| Some(hex.to_string())).ok_or_else(|| format!("`{name}` is #RRGGBB, or `own`.")),
        };
        let wanted = Self {
            theme: text("theme").map(find).transpose()?,
            accent: colour("accent")?,
            window: colour("window_colour")?,
            solid: match args.get("solid_percent").filter(|v| !v.is_null()) {
                None => None,
                Some(v) => Some(
                    v.as_i64()
                        .filter(|p| (see_through::DEFAULT_LOWEST..=see_through::FULL).contains(p))
                        .ok_or("`solid_percent` is a whole number from 80 to 100.")?,
                ),
            },
            icons: text("icons").map(|i| IconStyle::named(i).ok_or("`icons` is colour, one-tone or accent.")).transpose()?,
            keep_wallpaper: args["keep_wallpaper"].as_bool(),
            match_wallpaper: args["match_wallpaper"].as_bool() == Some(true),
        };
        let nothing = wanted.theme.is_none()
            && wanted.accent.is_none()
            && wanted.window.is_none()
            && wanted.solid.is_none()
            && wanted.icons.is_none()
            && wanted.keep_wallpaper.is_none()
            && !wanted.match_wallpaper;
        if nothing {
            return Err("Say what to change: `theme`, `accent`, `window_colour`, `solid_percent`, `icons`, `keep_wallpaper` or `match_wallpaper`.".into());
        }
        if wanted.match_wallpaper && (wanted.theme.is_some() || wanted.accent.is_some() || wanted.window.is_some()) {
            return Err("`match_wallpaper` chooses the colours; give it without `theme`, `accent` and `window_colour`.".into());
        }
        Ok(wanted)
    }

    fn put(&self, kept: &mut appearance::Kept, day: bool) {
        // First, so a look in the same call already minds it.
        if let Some(keep) = self.keep_wallpaper {
            kept.keep_wallpaper = keep;
        }
        if let Some(theme) = self.theme {
            kept.choose(theme, day);
        }
        if let Some(window) = &self.window {
            kept.set_window(window, day);
        }
        if let Some(accent) = &self.accent {
            kept.set_accent(accent);
        }
        if let Some(solid) = self.solid {
            kept.solid = solid;
        }
        if let Some(icons) = self.icons {
            kept.icons = icons;
        }
    }
}

/// A look by its id, or by what it was called before. An unknown one is an error that names them
/// all, not a quiet fallback.
fn find(id: &str) -> Result<&'static looks::Theme, String> {
    looks::find(&id.to_lowercase()).ok_or_else(|| {
        let all: Vec<_> = looks::all().iter().map(|t| t.id.as_str()).collect();
        format!("There is no theme called \"{id}\". The themes are: {}.", all.join(", "))
    })
}

/// What was done, read back from the shell and not from the request.
fn answer(ui: &App) -> Value {
    let id = ui.get_settings_theme();
    let mut said = json!({
        "theme": id.as_str(),
        "name": looks::find(&id).map_or("", |t| t.name.as_str()),
        "dark": ui.get_settings_dark_mode(),
        "wallpaper": ui.get_wallpaper_path().to_string(),
        "writing": "window frames, terminal colours and the GTK scheme are written just after this answer",
    });
    if let (Some(said), Value::Object(more)) = (said.as_object_mut(), appearance::for_describe()) {
        said.extend(more);
    }
    said
}

#[cfg(test)]
mod tests {
    const SOURCE: &str = include_str!("control_theme.rs");

    /// The grade is the point of this file's header: a mind repainting the desktop is for the
    /// person's grade to stop.
    #[test]
    fn choosing_a_theme_is_sensitive() {
        let action = &SOURCE[SOURCE.find("Action::new(\n            \"set_theme\"").expect("set_theme is declared")..];
        let action = &action[..action.find("move |args|").unwrap()];
        assert!(action.contains(".risk(\"sensitive\")"), "set_theme must be sensitive");
    }

    /// The handler goes through the one function Settings uses, so a pointer and a mind cannot
    /// end in different places, and it never runs a process itself.
    #[test]
    fn the_action_is_the_settings_path_and_runs_nothing_itself() {
        let body = &SOURCE[SOURCE.find("move |args|").unwrap()..SOURCE.find("/// What was done").unwrap()];
        assert!(body.contains("appearance::change(") && body.contains("appearance::match_wallpaper("));
        for blocking in ["Command::new", "std::fs::", "sleep("] {
            assert!(!body.contains(blocking), "{blocking} on the UI thread");
        }
    }

    /// Dark mode is a setting a restart reads back (sensitive, by the #48 rule), set through the
    /// tile's own callback and nothing beside it.
    #[test]
    fn dark_mode_is_sensitive_and_goes_through_the_tiles_callback() {
        let action = &SOURCE[SOURCE.find("\"set_dark_style\",").expect("set_dark_style is declared")..];
        let action = &action[..action.find("/// What a call of").unwrap()];
        assert!(action.contains(".risk(\"sensitive\")"), "set_dark_style saves a setting, so it is sensitive");
        assert!(action.contains("ui.invoke_toggle_dark_mode()"), "the same path the tile and Settings take");
        assert!(!action.contains("set_dark("), "no second path beside the tile's");
        for blocking in ["Command::new", "std::fs::", "sleep("] {
            assert!(!action.contains(blocking), "{blocking} on the UI thread");
        }
    }

    fn read(args: serde_json::Value) -> Result<super::Wanted, String> {
        super::Wanted::read(&args)
    }

    #[test]
    fn a_mind_may_use_the_old_names_and_the_new_ones() {
        for (said, id) in [("dusk", "dusk"), ("Silver", "silver"), ("nightfall", "dusk"), ("lake", "midnight"), ("first-light", "midnight"), ("bridge", "graphite")] {
            assert_eq!(read(serde_json::json!({ "theme": said })).unwrap().theme.unwrap().id, id);
        }
        assert!(read(serde_json::json!({ "theme": "glass" })).err().unwrap().contains("dusk, forest"));
    }

    #[test]
    fn every_choice_of_the_page_is_an_act_and_a_wrong_one_changes_nothing() {
        let wanted = read(serde_json::json!({
            "theme": "sand", "accent": "#7BE0B0", "window_colour": "own", "solid_percent": 88, "icons": "one-tone", "keep_wallpaper": false
        }))
        .unwrap();
        let mut kept = crate::appearance::Kept::read(&crate::wire::settings::UserSettings::default(), 95, 100);
        wanted.put(&mut kept, true);
        assert_eq!((kept.now.theme.as_str(), kept.now.accent.as_str(), kept.now.window.as_str(), kept.solid), ("sand", "#7BE0B0", "", 88));
        assert_eq!((kept.icons.id(), kept.wallpaper.as_str()), ("one-tone", "first-light"), "the look brought its picture");
        for bad in [
            serde_json::json!({}),
            serde_json::json!({ "accent": "red" }),
            serde_json::json!({ "window_colour": "#12" }),
            serde_json::json!({ "solid_percent": 30 }),
            serde_json::json!({ "icons": "glass" }),
            serde_json::json!({ "match_wallpaper": true, "theme": "dusk" }),
        ] {
            assert!(read(bad.clone()).is_err(), "{bad}");
        }
    }

    /// Describe lists exactly the themes the action accepts.
    #[test]
    fn describe_lists_the_themes_the_action_accepts() {
        let say = crate::wire::theme::for_describe("silver", false);
        assert_eq!(say["style"]["on"], "light");
        for t in say["themes"].as_array().unwrap() {
            assert!(super::looks::find(t["id"].as_str().unwrap()).is_some());
        }
    }
}
