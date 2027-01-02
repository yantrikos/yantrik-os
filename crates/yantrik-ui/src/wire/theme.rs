//! The look outside the shell's own window. The eight looks are files in
//! `crates/yantrik-design-tokens/themes/`, read by one catalogue for the shell and every app
//! (`yantrik_app_runtime::theme::looks`); which one is on, and the person's own colours on it, is
//! `crate::appearance`'s. What a look reaches from here, on a worker:
//!
//!   * labwc's `themerc` (title bars, menus and the Alt+Tab list, so the window frames match),
//!   * foot's colours (a terminal opened afterwards; one already open keeps its colours),
//!   * the GTK colour scheme (apps that follow it, and the settings files GTK 3 and 4 read).
//!
//! Nothing here runs a process on the UI thread: `labwc --reconfigure` and `gsettings` are on the
//! worker, each with a timeout of its own, and a missing tool is a log line, not an error the
//! person is shown for a program their machine never had.
//!
//! The person's own files are edited, not replaced: foot's `[colors]` section and the one GTK
//! key are swapped inside whatever else the file says, and a block this wrote is recognised by
//! its marker lines and replaced in place on the next choice.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::App;
use yantrik_app_runtime::theme::looks::Look;

/// Give a window of the shell's own (an agent's pop-out, the capture bar) the shell's theme:
/// dark or light, the accent, any community theme. Every Slint window has its own copy of every
/// global, so a window made without this draws the stock dark palette whatever the person chose.
/// A macro because each window is its own generated type. Writes only what differs, so calling
/// it on every open costs nothing.
macro_rules! sync_window_theme {
    ($ui:expr, $window:expr) => {{
        use crate::{AccentPreset, ThemeMode, ThemeOverrides};
        macro_rules! copy {
            ($global:ty, $get:ident, $set:ident) => {{
                let want = $ui.global::<$global>().$get();
                if $window.global::<$global>().$get() != want {
                    $window.global::<$global>().$set(want);
                }
            }};
        }
        copy!(ThemeMode, get_dark, set_dark);
        copy!(ThemeMode, get_has_look, set_has_look);
        copy!(ThemeMode, get_look_window, set_look_window);
        copy!(ThemeMode, get_look_side, set_look_side);
        copy!(ThemeMode, get_look_group, set_look_group);
        copy!(ThemeMode, get_look_control, set_look_control);
        copy!(ThemeMode, get_look_line, set_look_line);
        copy!(ThemeMode, get_look_text, set_look_text);
        copy!(ThemeMode, get_look_second_text, set_look_second_text);
        copy!(ThemeMode, get_look_accent, set_look_accent);
        copy!(ThemeMode, get_look_on_accent, set_look_on_accent);
        copy!(ThemeMode, get_look_accent_ink, set_look_accent_ink);
        copy!(ThemeMode, get_ink_y, set_ink_y);
        copy!(ThemeMode, get_ink_needs_you, set_ink_needs_you);
        copy!(ThemeMode, get_ink_mind, set_ink_mind);
        copy!(ThemeMode, get_ink_success, set_ink_success);
        copy!(ThemeMode, get_ink_danger, set_ink_danger);
        copy!(ThemeMode, get_ink_warning, set_ink_warning);
        copy!(ThemeMode, get_ink_grade, set_ink_grade);
        copy!(ThemeMode, get_ink_amber, set_ink_amber);
        copy!(ThemeMode, get_ink_cyan, set_ink_cyan);
        copy!(ThemeMode, get_ink_purple, set_ink_purple);
        copy!(ThemeMode, get_plate, set_plate);
        copy!(ThemeMode, get_icon_style, set_icon_style);
        copy!(AccentPreset, get_index, set_index);
        copy!(ThemeOverrides, get_enabled, set_enabled);
        copy!(ThemeOverrides, get_bg_deep_override, set_bg_deep_override);
        copy!(ThemeOverrides, get_bg_surface_override, set_bg_surface_override);
        copy!(ThemeOverrides, get_bg_card_override, set_bg_card_override);
        copy!(ThemeOverrides, get_bg_elevated_override, set_bg_elevated_override);
        copy!(ThemeOverrides, get_amber_override, set_amber_override);
        copy!(ThemeOverrides, get_cyan_override, set_cyan_override);
        copy!(ThemeOverrides, get_text_primary_override, set_text_primary_override);
        copy!(ThemeOverrides, get_text_secondary_override, set_text_secondary_override);
        copy!(ThemeOverrides, get_text_dim_override, set_text_dim_override);
        copy!(ThemeOverrides, get_accent_override, set_accent_override);
    }};
}
pub(crate) use sync_window_theme;

// The file writers live beside this; re-exported so callers and the tests keep one path.
pub use super::theme_files::*;

pub use yantrik_app_runtime::theme::looks::{all, find, find_or_default, Theme, DEFAULT};
#[cfg(test)]
use yantrik_app_runtime::theme::looks::{parse, FILES};

/// Run `program args` and wait at most `limit`; the child is killed past it. `Err` says why not.
fn run_for(program: &str, args: &[&str], limit: Duration) -> Result<(), String> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    let deadline = std::time::Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("{program} exited {status}")),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} did not answer in {limit:?}"));
            }
            Err(e) => return Err(format!("{program}: {e}")),
        }
    }
}

/// Everything outside the shell's own window, for a theme. Blocking (files, then two programs):
/// call it from a worker only.
pub fn apply_to_machine(t: &Theme) {
    match write_files(t, &Dirs::from_env()) {
        Ok(written) => {
            // Only when the file changed: a start that finds its theme already written must not
            // make the compositor redraw every window for nothing.
            if written.themerc_changed {
                if run_for("labwc", &["--reconfigure"], Duration::from_secs(3)).is_err() {
                    tracing::info!("labwc was not told to reload its theme; window frames change at the next start");
                }
            }
        }
        Err(_) => tracing::warn!("Not every theme file could be written"),
    }
    if run_for("gsettings", &["set", "org.gnome.desktop.interface", "color-scheme", gtk_scheme(t)], Duration::from_secs(3)).is_err() {
        tracing::info!("gsettings did not take the colour scheme; GTK apps follow settings.ini");
    }
}

/// The look as the programs outside are given it: its file, with the colours in force.
pub fn painted(t: &Theme, look: &Look, dark: bool) -> Theme {
    let mut t = t.clone();
    t.dark = dark;
    let p = &mut t.palette;
    for (place, colour) in [
        (&mut p.bg_deep, look.window),
        (&mut p.bg_surface, look.side),
        (&mut p.bg_card, look.group),
        (&mut p.bg_elevated, look.control),
        (&mut p.line, look.line),
        (&mut p.text_primary, look.text),
        (&mut p.text_secondary, look.second_text),
        (&mut p.accent, look.accent),
        (&mut p.on_accent, look.on_accent),
    ] {
        *place = hex(colour);
    }
    t
}

/// Name the desk, and when it is the Bridge, fill what it shows (cheap: cached readings, one worker).
pub fn set_desk(ui: &App, desk: &str) {
    if ui.get_desk().as_str() == desk {
        return;
    }
    ui.set_desk(desk.into());
    super::bridge::forget_drawn();
    if desk == "bridge" {
        super::bridge::shown(ui);
    }
}

/// What `describe shell` says about themes.
pub fn for_describe(current: &str, dark_on: bool) -> serde_json::Value {
    let mut said = serde_json::json!({
        "current": current,
        // Which of Dark and Light is on, and that both exist (#2153).
        "style": crate::theme_style::reading(dark_on),
        "themes": all().iter().map(|t| serde_json::json!({
            "id": t.id, "name": t.name, "dark": t.dark, "accent": t.palette.accent, "wallpaper": t.wallpaper,
        })).collect::<Vec<_>>(),
    });
    if let (Some(said), serde_json::Value::Object(more)) = (said.as_object_mut(), crate::appearance::for_describe()) {
        said.extend(more);
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    fn midnight() -> &'static Theme {
        find(DEFAULT).expect("Midnight ships")
    }

    #[test]
    fn every_theme_keeps_the_minds_teal_and_the_needs_you_amber() {
        // Teal means a mind and amber means it needs you, on every theme (colour system): a theme
        // may change the grounds and the accent, never what those two say.
        for t in all() {
            assert_eq!(t.palette.cyan.to_lowercase(), midnight().palette.cyan.to_lowercase(), "{} recolours the minds' teal", t.id);
            assert_eq!(t.palette.amber.to_lowercase(), midnight().palette.amber.to_lowercase(), "{} recolours needs-you amber", t.id);
        }
    }

    const MINIMAL: &str = r##"id = "x"
name = "X"
description = "d"
dark = true
accent = "cyan"
wallpaper = "nightfall"
overrides = false
[palette]
bg_deep = "#000000"
bg_surface = "#000000"
bg_card = "#000000"
bg_elevated = "#000000"
amber = "#000000"
cyan = "#000000"
text_primary = "#000000"
text_secondary = "#000000"
text_dim = "#000000"
line = "#000000"
on_accent = "#ffffff"
accent = "#000000"
"##;

    #[test]
    fn a_theme_names_its_desk_lake_when_it_does_not_and_only_a_desk_that_exists() {
        assert_eq!(parse(MINIMAL).unwrap().desk, "lake", "absent: the default");
        assert_eq!(parse(&MINIMAL.replace("overrides = false", "overrides = false\ndesk = \"bridge\"")).unwrap().desk, "bridge");
        assert_eq!(parse(&MINIMAL.replace("overrides = false", "overrides = false\ndesk = \"lake\"")).unwrap().desk, "lake");
        assert!(parse(&MINIMAL.replace("overrides = false", "overrides = false\ndesk = \"orbit\"")).is_err(), "a third desk is refused");
        assert!(all().iter().all(|t| t.desk == "lake"), "a look is colours: it moves nothing on the desk");
        assert_eq!(midnight().desk, "lake");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-theme-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn every_shipped_theme_parses_and_names_things_that_exist() {
        assert_eq!(FILES.len(), all().len(), "a theme file that does not parse is left out at run time; here it fails");
        assert_eq!(all().len(), 8);
        assert_eq!(all()[0].id, DEFAULT, "the default theme leads the cards");
        for t in all() {
            assert!(crate::wire::settings::WALLPAPER_PRESETS.contains(&t.wallpaper.as_str()), "{} names wallpaper {}", t.id, t.wallpaper);
            assert!(yantrik_app_runtime::theme::ACCENTS.iter().any(|(n, _)| *n == t.accent), "{} accent {} is not one Settings offers", t.id, t.accent);
            for c in [&t.palette.bg_deep, &t.palette.bg_surface, &t.palette.bg_card, &t.palette.bg_elevated, &t.palette.amber, &t.palette.cyan, &t.palette.text_primary, &t.palette.text_secondary, &t.palette.text_dim, &t.palette.accent] {
                assert!(rgb(c).is_some(), "{}: {c} is not #rrggbb", t.id);
            }
        }
        let ids: Vec<_> = all().iter().map(|t| &t.id).collect();
        assert_eq!(ids.len(), ids.iter().collect::<std::collections::HashSet<_>>().len(), "ids are unique");
    }

    /// A colour of the person's own reaches the menus and the terminal as well.
    #[test]
    fn what_is_written_outside_wears_the_colours_in_force() {
        let look = Look::resolve("dusk", true, "#2B2410", "#7BE0B0");
        let t = painted(find("dusk").unwrap(), &look, true);
        assert!(foot_block(&t).contains("background=2b2410"));
        assert!(themerc(&t).lines().any(|l| l == "menu.items.active.bg.color: #7be0b0"));
        let plain = painted(find("dusk").unwrap(), &Look::resolve("dusk", true, "", ""), true);
        assert_eq!(themerc(&plain).to_lowercase(), themerc(find("dusk").unwrap()).to_lowercase());
    }

    #[test]
    fn settings_and_the_window_resolve_the_same_palette() {
        for theme in all() {
            let look = Look::resolve(&theme.id, theme.dark, "", "");
            let p = &theme.palette;
            for (key, value) in [
                (&p.bg_deep, look.window), (&p.bg_surface, look.side), (&p.bg_card, look.group),
                (&p.bg_elevated, look.control), (&p.line, look.line), (&p.text_primary, look.text),
                (&p.text_secondary, look.second_text), (&p.accent, look.accent), (&p.on_accent, look.on_accent),
            ] {
                assert_eq!(rgb(key), Some(value), "{}: {key}", theme.id);
            }
        }
    }

    #[test]
    fn the_themerc_changes_only_colours_and_every_colour_arrives() {
        let night = find("nightfall").unwrap();
        let rc = themerc(night);
        for (key, value) in frame_colours(night) {
            assert!(rc.lines().any(|l| l == format!("{key}: {value}")), "{key} should be {value}");
        }
        // Everything that is not a colour of the theme is the shipped file, line for line.
        let coloured: Vec<_> = frame_colours(night).into_iter().map(|(k, _)| k).collect();
        for line in BASE_THEMERC.lines() {
            let key = line.split_once(':').map(|(k, _)| k.trim());
            if !key.is_some_and(|k| coloured.contains(&k)) {
                assert!(rc.lines().any(|l| l == line), "lost a line of the shipped themerc: {line:?}");
            }
        }
        assert!(!rc.lines().any(|l| !l.starts_with('#') && l.contains("hover.bg.color")), "no per-button hover colour: labwc 0.8.3 has no such key, and no red close (#1739)");
        assert!(rc.contains("osd.window-switcher.item.active.border.width: 2"), "sizes are untouched");
        assert!(!rc.contains("#4ecdc4"), "no teal in a menu: teal marks minds");
        let again = themerc(night);
        assert_eq!(rc, again, "writing it twice writes the same file, so the second reconfigure never happens");
    }

    /// A selected row's fill is one token and each theme brings its own dim ink, so the pair is
    /// held to 4.5:1 on every dark theme: a fill chosen against Lake's ink alone left
    /// Nightfall's at 4.49.
    #[test]
    fn every_dark_themes_dim_ink_reads_on_a_selected_row() {
        let tokens = include_str!("../../../yantrik-design-tokens/slint/theme.slint");
        let line = tokens.lines().find(|l| l.contains("out property <color> bg-selected:")).expect("the token");
        let fill = line.split("ThemeMode.dark ? ").nth(1).and_then(|s| s.get(..7)).expect("its dark value");
        let luminance = |hex: &str| -> f64 {
            let c = rgb(hex).unwrap_or_else(|| panic!("{hex} is not a colour"));
            let linear = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
        };
        let mut seen = 0;
        for t in all().iter().filter(|t| t.dark) {
            let (ink, ground) = (luminance(&t.palette.text_dim), luminance(fill));
            let ratio = (ink.max(ground) + 0.05) / (ink.min(ground) + 0.05);
            assert!(ratio >= 4.5, "{}: text_dim {} on bg-selected {fill} is {ratio:.2}:1", t.id, t.palette.text_dim);
            seen += 1;
        }
        assert!(seen >= 2, "Lake and Nightfall at least");
    }

    /// The third-party window frame is the app shell's, identical under every theme (#1739).
    #[test]
    fn a_third_party_frame_is_the_shells_under_every_theme() {
        for t in all() {
            let colours: std::collections::HashMap<_, _> = frame_colours(t).into_iter().collect();
            assert_eq!(colours["window.active.border.color"], "#a6dafe", "{}", t.id);
            assert_eq!(colours["window.inactive.border.color"], "#41516a", "{}", t.id);
            assert_eq!(colours["window.active.title.bg.color"], "#1c344f", "{}", t.id);
            assert_eq!(colours["window.inactive.title.bg.color"], "#0b1524", "{}", t.id);
        }
    }

    /// The shipped themerc is what a session wears before the shell has written the theme's own:
    /// its frame must be the one the shell writes, so the file and the derivation cannot drift apart.
    #[test]
    fn the_shipped_themerc_frames_a_window_as_midnight_does() {
        let colours: std::collections::HashMap<_, _> = frame_colours(midnight()).into_iter().collect();
        for key in FRAME.iter().map(|(k, _)| *k) {
            let line = format!("{key}: {}", colours[key]);
            assert!(BASE_THEMERC.lines().any(|l| l == line), "config/labwc/themerc should say `{line}`");
        }
    }

    /// labwc 0.8.3 is the packaged version (packaging/labwc patches Debian trixie's 0.8.3-1). Every
    /// key of the shipped themerc is one its parser reads, none is one it only complains about, the
    /// third-party frame has the spec's size and the glyphs it names exist (#1739).
    #[test]
    fn the_shipped_themerc_uses_only_keys_labwc_0_8_3_parses() {
        let parsed: Vec<&str> = include_str!("fixtures/labwc-0.8.3-theme-keys.txt").lines().filter(|l| !l.starts_with('#')).collect();
        let unsupported = ["titlebar.height", "padding.height"];
        let mut keys = std::collections::HashMap::new();
        for line in BASE_THEMERC.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')) {
            let (k, v) = line.split_once(':').unwrap_or_else(|| panic!("not a key: {line:?}"));
            let k = k.trim();
            assert!(parsed.contains(&k), "labwc 0.8.3 does not parse `{k}`");
            assert!(!unsupported.contains(&k), "labwc 0.8.3 rejects `{k}`");
            keys.insert(k.to_string(), v.trim().to_string());
        }
        for (k, v) in [
            ("border.width", "1"), ("window.label.text.justify", "Left"), ("window.button.width", "46"), ("window.button.height", "44"),
            ("window.button.spacing", "0"), ("window.button.hover.bg.corner-radius", "0"), ("window.titlebar.padding.height", "0"),
            ("window.active.shadow.size", "0"), ("window.inactive.shadow.size", "0"),
        ] {
            assert_eq!(keys.get(k).map(String::as_str), Some(v), "{k}");
        }
        for (k, v) in FRAME {
            assert_eq!(keys.get(k).map(String::as_str), Some(v), "{k}");
        }
    }

    /// The glyphs labwc draws: one PNG per button and state, centred in the full 46x44 target.
    #[test]
    fn the_button_glyphs_exist_at_the_full_target_size() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/labwc");
        for name in ["iconify", "max", "max_toggled", "close"] {
            for state in ["active", "inactive"] {
                let bytes = std::fs::read(dir.join(format!("{name}-{state}.png"))).unwrap_or_else(|e| panic!("{name}-{state}.png: {e}"));
                assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "{name}-{state} is a PNG");
                let (w, h) = (u32::from_be_bytes(bytes[16..20].try_into().unwrap()), u32::from_be_bytes(bytes[20..24].try_into().unwrap()));
                assert_eq!((w, h), (46, 44), "{name}-{state}");
            }
        }
    }

    #[test]
    fn the_alt_tab_list_wears_the_theme() {
        for t in all() {
            let rc = themerc(t);
            assert!(rc.lines().any(|l| l == format!("osd.bg.color: {}", t.palette.bg_surface)), "{}", t.id);
            assert!(rc.lines().any(|l| l == "window.active.title.bg.color: #1c344f"), "{}", t.id);
        }
        assert_ne!(themerc(midnight()), themerc(find("nightfall").unwrap()));
    }

    #[test]
    fn a_derived_edge_sits_between_its_surface_and_the_text() {
        assert_eq!(mix("#000000", "#ffffff", 0.0), "#000000");
        assert_eq!(mix("#000000", "#ffffff", 1.0), "#ffffff");
        assert_eq!(mix("#000000", "#ffffff", 0.5), "#808080");
        assert_eq!(mix("nonsense", "#ffffff", 0.0), "#000000", "a bad colour does not panic");
    }

    #[test]
    fn foot_keeps_the_persons_settings_and_swaps_only_the_colours() {
        let block = foot_block(midnight());
        assert!(block.contains("background=101D3C") && block.contains("foreground=C2D2F0"));

        // The ISO's file: fonts, scrollback and a [colors] section in the middle.
        let iso = "[main]\nfont=DejaVu Sans Mono:size=11\n\n[colors]\nbackground=0c0b10\nforeground=c8c8d0\nregular0=1a1a2e\n\n[cursor]\nstyle=beam\n";
        let merged = merge_foot(iso, &block);
        assert!(merged.contains("font=DejaVu Sans Mono:size=11") && merged.contains("[cursor]\nstyle=beam"), "{merged}");
        assert!(!merged.contains("0c0b10") && !merged.contains("regular0=1a1a2e"), "the old colours are gone");
        assert_eq!(merged.matches("[colors]").count(), 1);

        // Choosing again replaces the block where it stands, wherever the person moved it.
        let night = foot_block(find("nightfall").unwrap());
        let again = merge_foot(&merged, &night);
        assert_eq!(again.matches(FOOT_BEGIN).count(), 1, "one block, not two");
        assert!(again.contains("background=241B48") && !again.contains("background=101D3C"));
        assert!(again.contains("font=DejaVu Sans Mono:size=11") && again.contains("[cursor]\nstyle=beam"));
        assert_eq!(merge_foot(&again, &night), again, "the same choice twice is the same file");

        // A file with no colours gets them at the end, after what was there; an empty one is just the block.
        let plain = merge_foot("[main]\nfont=monospace\n", &block);
        assert!(plain.starts_with("[main]\nfont=monospace\n\n") && plain.ends_with(&block), "{plain}");
        assert_eq!(merge_foot("", &block), block);
    }

    #[test]
    fn the_gtk_scheme_follows_the_dark_flag_and_the_ini_keeps_its_other_keys() {
        assert_eq!(gtk_scheme(midnight()), "prefer-dark");
        let mut light = midnight().clone();
        light.dark = false;
        assert_eq!(gtk_scheme(&light), "default");

        let ini = "[Settings]\ngtk-theme-name=Adwaita\ngtk-application-prefer-dark-theme=0\ngtk-font-name=Barlow 10\n\n[Other]\nx=1\n";
        let merged = merge_ini_key(ini, "gtk-application-prefer-dark-theme", "1");
        assert!(merged.contains("gtk-application-prefer-dark-theme=1") && !merged.contains("prefer-dark-theme=0"));
        assert!(merged.contains("gtk-theme-name=Adwaita") && merged.contains("gtk-font-name=Barlow 10") && merged.contains("[Other]\nx=1"));
        assert_eq!(merge_ini_key("", "k", "v"), "[Settings]\nk=v\n");
        assert_eq!(merge_ini_key("[Other]\nx=1\n", "k", "v"), "[Other]\nx=1\n\n[Settings]\nk=v\n");
        assert_eq!(merge_ini_key("[Settings]\nx=1\n", "k", "v"), "[Settings]\nk=v\nx=1\n");
        // A key of the same name in another section is not this one.
        assert_eq!(merge_ini_key("[Other]\nk=old\n[Settings]\nx=1\n", "k", "v"), "[Other]\nk=old\n[Settings]\nk=v\nx=1\n");
    }

    #[test]
    fn writing_a_theme_writes_the_frame_the_terminal_and_gtk_and_a_repeat_changes_nothing() {
        let root = scratch("write");
        let dirs = Dirs { config: root.join("config"), data: root.join("data") };
        std::fs::create_dir_all(dirs.config.join("foot")).unwrap();
        std::fs::write(dirs.config.join("foot/foot.ini"), "[main]\nfont=monospace\n").unwrap();

        let first = write_files(find("nightfall").unwrap(), &dirs).expect("written");
        assert_eq!(
            std::fs::read_to_string(dirs.config.join("foot/foot.ini.before-yantrik-theme")).unwrap(),
            "[main]\nfont=monospace\n",
            "the person's own foot.ini is kept the first time"
        );
        assert!(first.themerc_changed, "a new frame: the compositor is told");
        let rc = std::fs::read_to_string(dirs.themerc()).unwrap();
        assert!(rc.contains("osd.bg.color: #382C64"));
        let foot = std::fs::read_to_string(dirs.config.join("foot/foot.ini")).unwrap();
        assert!(foot.contains("font=monospace") && foot.contains("background=241B48"));
        for gtk in ["gtk-3.0", "gtk-4.0"] {
            let ini = std::fs::read_to_string(dirs.config.join(gtk).join("settings.ini")).unwrap();
            assert!(ini.contains("gtk-application-prefer-dark-theme=1"), "{gtk}");
        }

        let second = write_files(find("nightfall").unwrap(), &dirs).expect("written");
        assert!(!second.themerc_changed, "the same theme again: no reconfigure, no flicker");

        let back = write_files(midnight(), &dirs).unwrap();
        assert_eq!(
            std::fs::read_to_string(dirs.config.join("foot/foot.ini.before-yantrik-theme")).unwrap(),
            "[main]\nfont=monospace\n",
            "and not replaced by a later copy of ours"
        );
        assert!(back.themerc_changed);
        assert!(std::fs::read_to_string(dirs.themerc()).unwrap().contains("osd.bg.color: #1B2C55"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_that_cannot_be_written_does_not_stop_the_others() {
        let root = scratch("blocked");
        let dirs = Dirs { config: root.join("config"), data: root.join("data") };
        // foot's folder is a FILE: foot.ini cannot be created under it.
        std::fs::create_dir_all(&dirs.config).unwrap();
        std::fs::write(dirs.config.join("foot"), "in the way").unwrap();
        let result = write_files(midnight(), &dirs);
        assert!(result.is_err(), "the failure is reported");
        assert!(dirs.themerc().exists(), "but the window frames were written");
        assert!(dirs.config.join("gtk-3.0/settings.ini").exists(), "and GTK's file");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unknown_theme_is_an_error_that_names_the_choices() {
        assert!(find("no-such-place").is_none());
        assert_eq!(find_or_default("no-such-place").map(|t| t.id.as_str()), Some(DEFAULT), "an old settings file lands on the default");
        let say = for_describe("lake", true);
        assert_eq!(say["current"], "lake");
        assert_eq!(say["themes"][0]["id"], DEFAULT);
        assert_eq!(say["themes"].as_array().unwrap().len(), all().len());
    }

    #[test]
    fn a_program_that_hangs_is_killed_and_one_that_is_missing_is_a_message() {
        let started = std::time::Instant::now();
        let hung = run_for("sleep", &["5"], Duration::from_millis(200));
        assert!(hung.unwrap_err().contains("did not answer"));
        assert!(started.elapsed() < Duration::from_secs(3), "it did not wait for the sleep");
        assert!(run_for("yantrik-no-such-program", &[], Duration::from_secs(1)).is_err());
        assert!(run_for("true", &[], Duration::from_secs(2)).is_ok());
    }

    /// The playbook's rule, as a test: no blocking call on the UI thread. The two functions the
    /// UI thread calls hold no process and no file I/O of their own; the work is in the one that
    /// a worker runs.
    #[test]
    fn the_ui_thread_functions_run_no_process() {
        let source = include_str!("theme.rs");
        let body = |source: &'static str, name: &str| {
            let at = source.find(&format!("pub fn {name}(")).unwrap();
            let rest = &source[at..];
            let end = rest.find("\n}\n").unwrap();
            &rest[..end]
        };
        let appearance = include_str!("../appearance/mod.rs");
        for (source, name) in [(source, "set_desk"), (appearance, "change"), (appearance, "restore"), (appearance, "on_minute")] {
            let text = body(source, name);
            for blocking in ["Command::new", "run_for(", "write_files(", "std::fs::", "apply_to_machine("] {
                // The machine's part is only ever handed to a thread.
                if blocking == "apply_to_machine(" {
                    assert!(!text.contains(blocking) || text.contains("std::thread::spawn(move || theme::apply_to_machine(&painted))"), "{name} must run it on a worker");
                } else {
                    assert!(!text.contains(blocking), "{name} must not call {blocking} on the UI thread");
                }
            }
        }
    }
}
