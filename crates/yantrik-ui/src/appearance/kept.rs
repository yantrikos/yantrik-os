//! Everything the Appearance page changes, as one value: what a press makes of it, and what the
//! settings file says of it. No window and no file here, so each rule is tested by itself.

use yantrik_app_runtime::theme::looks::{self, Look, Theme};
use yantrik_app_runtime::theme::IconStyle;

use crate::wire::settings::UserSettings;

use super::hues::hex;

/// Light, dark, or whichever the sun says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
    Auto,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::Auto];

    pub fn id(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Auto => "automatic",
        }
    }

    fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    fn of(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Light }
    }
}

/// A look with the person's own colours on it, if any: `#RRGGBB`, or empty for the look's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub theme: String,
    pub window: String,
    pub accent: String,
}

impl Choice {
    fn plain(theme: &str) -> Self {
        Self { theme: theme.into(), window: String::new(), accent: String::new() }
    }

    /// One line in the settings file: `dusk/#241B48/#7BE0B0`.
    fn line(&self) -> String {
        format!("{}/{}/{}", self.theme, self.window, self.accent)
    }

    /// Only a look of the kind asked for; anything else is the kind's first look.
    fn read(line: &str, dark: bool) -> Self {
        let mut parts = line.split('/');
        let theme = parts.next().and_then(looks::find).filter(|t| t.dark == dark);
        let Some(theme) = theme else {
            return Self::plain(if dark { "dusk" } else { "sand" });
        };
        let mut colour = || parts.next().filter(|c| looks::rgb(c).is_some()).unwrap_or_default().to_string();
        Self { theme: theme.id.clone(), window: colour(), accent: colour() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub now: Choice,
    pub dark: bool,
    pub mode: Mode,
    /// What was on last of each kind, for when the other one comes back.
    pub last_light: Choice,
    pub last_dark: Choice,
    pub keep_wallpaper: bool,
    pub wallpaper: String,
    pub icons: IconStyle,
    /// How solid windows are, 80 to 100 percent.
    pub solid: i64,
    /// Text size in percent.
    pub text: i32,
}

impl Kept {
    pub fn read(s: &UserSettings, solid: i64, text: i32) -> Self {
        Self {
            now: Choice { theme: s.theme.clone(), window: s.window_color.clone(), accent: s.accent_override.clone() },
            dark: s.dark_mode,
            mode: Mode::named(&s.look_mode).unwrap_or(Mode::of(s.dark_mode)),
            last_light: Choice::read(&s.light_look, false),
            last_dark: Choice::read(&s.dark_look, true),
            keep_wallpaper: s.keep_wallpaper,
            wallpaper: s.wallpaper.clone(),
            icons: IconStyle::named(&s.icon_style).unwrap_or_default(),
            solid,
            text,
        }
    }

    pub fn write(&self, s: &mut UserSettings) {
        s.theme.clone_from(&self.now.theme);
        s.window_color.clone_from(&self.now.window);
        s.accent_override.clone_from(&self.now.accent);
        s.dark_mode = self.dark;
        s.look_mode = self.mode.id().into();
        s.light_look = self.last_light.line();
        s.dark_look = self.last_dark.line();
        s.keep_wallpaper = self.keep_wallpaper;
        s.wallpaper.clone_from(&self.wallpaper);
        s.icon_style = self.icons.id().into();
    }

    /// The colours in force.
    pub fn look(&self) -> Look {
        Look::resolve(&self.now.theme, self.dark, &self.now.window, &self.now.accent)
    }

    pub fn theme(&self) -> &'static Theme {
        looks::find_or_default(&self.now.theme).expect("the looks ship")
    }

    /// One of the eight.
    pub fn choose(&mut self, theme: &Theme, day: bool) {
        self.leave();
        self.now = Choice::plain(&theme.id);
        self.dark = theme.dark;
        self.with_wallpaper();
        self.settle(day);
    }

    pub fn set_mode(&mut self, mode: Mode, day: bool) {
        self.mode = mode;
        self.turn(match mode {
            Mode::Light => false,
            Mode::Dark => true,
            Mode::Auto => !day,
        });
    }

    /// Light to dark or back: what was on last of that kind comes back.
    pub fn turn(&mut self, dark: bool) {
        if dark == self.dark {
            return;
        }
        self.leave();
        self.now = if dark { self.last_dark.clone() } else { self.last_light.clone() };
        self.dark = dark;
        self.with_wallpaper();
    }

    /// False: not a colour. Empty is the look's own again.
    pub fn set_accent(&mut self, colour: &str) -> bool {
        let Some(colour) = colour_or_none(colour) else { return false };
        let own = Look::resolve(&self.now.theme, self.dark, &self.now.window, "").accent;
        self.now.accent = colour.filter(|c| *c != own).map(hex).unwrap_or_default();
        true
    }

    /// False: not a colour. A light colour makes a light desktop, whatever it was; the accent stays.
    pub fn set_window(&mut self, colour: &str, day: bool) -> bool {
        let Some(colour) = colour_or_none(colour) else { return false };
        let accent = self.look().accent;
        let own = |t: &Theme| looks::rgb(&t.palette.bg_deep);
        let window = colour.or(own(self.theme()));
        let dark = Look::resolve("", true, &window.map(hex).unwrap_or_default(), "").is_dark();
        if dark != self.dark {
            self.leave();
            // The look of the other kind that has this very window, or the plainest of them.
            let other = looks::all().iter().find(|t| t.dark == dark && own(t) == window);
            self.now.theme = other.map_or(if dark { looks::DEFAULT } else { "silver" }, |t| t.id.as_str()).into();
            self.dark = dark;
        }
        self.now.window = window.filter(|w| Some(*w) != own(self.theme())).map(hex).unwrap_or_default();
        self.set_accent(&hex(accent));
        self.settle(day);
        true
    }

    /// Both at once, for this kind of desktop.
    pub fn set_both(&mut self, window: looks::Rgb, accent: looks::Rgb, day: bool) {
        self.set_window(&hex(window), day);
        self.set_accent(&hex(accent));
    }

    /// What is on becomes the last of its kind.
    fn leave(&mut self) {
        *(if self.dark { &mut self.last_dark } else { &mut self.last_light }) = self.now.clone();
    }

    fn with_wallpaper(&mut self) {
        if !self.keep_wallpaper {
            self.wallpaper.clone_from(&self.theme().wallpaper);
        }
    }

    /// A choice against the sun ends Automatic; the other one is then what is on.
    fn settle(&mut self, day: bool) {
        if self.mode != Mode::Auto || self.dark == day {
            self.mode = Mode::of(self.dark);
        }
    }
}

/// `Some(None)` for empty, None for what is no colour. The `#` may be left out.
fn colour_or_none(typed: &str) -> Option<Option<looks::Rgb>> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Some(None);
    }
    looks::rgb(&format!("#{}", typed.trim_start_matches('#'))).map(Some)
}

/// A file from before #2192, brought to what the page knows. True where something changed that an
/// app reading the file itself would not see.
pub fn bring_over(s: &mut UserSettings) -> bool {
    if !s.look_mode.is_empty() {
        return false;
    }
    // The Bridge drew its own desk. It stays until a look is chosen.
    if s.theme == "bridge" {
        s.desk = "bridge".into();
    }
    // Violet and pink were accents of their own; Nightfall's violet went with it.
    let violet_is_the_themes = s.theme == "nightfall";
    if s.accent_override.is_empty() {
        s.accent_override = match s.accent_color.as_str() {
            "purple" if !violet_is_the_themes => "#A794FF",
            "pink" => "#FF8FB8",
            _ => "",
        }
        .into();
    }
    s.accent_color = "cyan".into();
    // Empty was "never chosen", and drew the lake; now it is a solid colour.
    if s.wallpaper.is_empty() {
        s.wallpaper = crate::wire::settings::DEFAULT_WALLPAPER.into();
    }
    // Light was one pale palette under every theme; Silver is the nearest.
    let dark = looks::find(&s.theme).map(|t| t.dark);
    if s.window_color.is_empty() && dark.is_some_and(|d| d != s.dark_mode) {
        s.theme = if s.dark_mode { looks::DEFAULT } else { "silver" }.into();
    }
    !s.accent_override.is_empty()
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
