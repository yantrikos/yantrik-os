//! One catalogue for the shell and the application process. A look never owns the document.
use serde::Deserialize;
use std::sync::OnceLock;

/// The theme a new install starts on and a reset returns to.
pub const DEFAULT: &str = "midnight";

/// The order shown in Appearance. Old ids are aliases, never extra cards.
pub const FILES: &[&str] = &[
    include_str!("../../../../crates/yantrik-design-tokens/themes/midnight.toml"),
    include_str!("../../../../crates/yantrik-design-tokens/themes/dusk.toml"),
    include_str!("../../../../crates/yantrik-design-tokens/themes/forest.toml"),
    include_str!("../../../../crates/yantrik-design-tokens/themes/ember.toml"),
    include_str!("../../../../crates/yantrik-design-tokens/themes/berry.toml"),
    include_str!("../../../../crates/yantrik-design-tokens/themes/graphite.toml"),
    include_str!("../../../../crates/yantrik-design-tokens/themes/silver.toml"),
    include_str!("../../../../crates/yantrik-design-tokens/themes/sand.toml"),
];

/// The desks a theme may name. Lake is the default when the key is absent.
pub const DESKS: &[&str] = &["lake", "bridge"];

fn lake_desk() -> String {
    "lake".to_string()
}

/// Parse one theme file and refuse a desk that does not exist.
pub fn parse(text: &str) -> Result<Theme, String> {
    let theme: Theme = toml::from_str(text).map_err(|e| e.to_string())?;
    if !DESKS.contains(&theme.desk.as_str()) {
        return Err(format!(
            "theme \"{}\" names the desk \"{}\"; the desks are: {}",
            theme.id,
            theme.desk,
            DESKS.join(", ")
        ));
    }
    Ok(theme)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub description: String,
    pub dark: bool,
    /// An accent Settings offers: `cyan` (the soft blue), `purple` (violet) or `pink`.
    pub accent: String,
    /// A wallpaper preset id.
    pub wallpaper: String,
    /// Whether the palette replaces the built-in fallback.
    pub overrides: bool,
    /// Which desk draws the facts: `lake` (the default when absent) or `bridge`.
    #[serde(default = "lake_desk")]
    pub desk: String,
    pub palette: Palette,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Palette {
    pub bg_deep: String,
    pub bg_surface: String,
    pub bg_card: String,
    pub bg_elevated: String,
    pub amber: String,
    pub cyan: String,
    pub text_primary: String,
    pub text_secondary: String,
    pub text_dim: String,
    pub line: String,
    pub on_accent: String,
    pub accent: String,
}

/// Every shipped theme. A file that does not parse is a build-time mistake and a test fails on
/// it; at run time it is skipped, so one bad theme cannot take the Settings page with it.
pub fn all() -> &'static [Theme] {
    static THEMES: OnceLock<Vec<Theme>> = OnceLock::new();
    THEMES.get_or_init(|| {
        FILES
            .iter()
            .filter_map(|text| match parse(text) {
                Ok(theme) => Some(theme),
                Err(_) => {
                    tracing::error!("A shipped theme does not parse; it is left out");
                    None
                }
            })
            .collect()
    })
}

pub fn find(id: &str) -> Option<&'static Theme> {
    let name = match id {
        "lake" | "first-light" => "midnight",
        "nightfall" => "dusk",
        "bridge" => "graphite",
        other => other,
    };
    all().iter().find(|t| t.id == name)
}

/// The theme named, or the default when the name is unknown (a settings file from a newer or
/// older build).
pub fn find_or_default(id: &str) -> Option<&'static Theme> {
    find(id).or_else(|| find(DEFAULT))
}

pub type Rgb = [u8; 3];

/// Invalid custom values fall back to the selected look. Check ASCII before slicing.
pub fn rgb(value: &str) -> Option<Rgb> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// WCAG contrast of two colours, 1 to 21.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let luminance = |[r, g, b]: Rgb| {
        let channel = |v| {
            let x = f64::from(v) / 255.0;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b) + 0.05
    };
    let (a, b) = (luminance(a), luminance(b));
    a.max(b) / a.min(b)
}

/// Use on both Shell and standalone paths. A custom ground gets its own ink, and the
/// remaining surfaces stay in the same contrast polarity even for a mid-grey ground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub window: Rgb,
    pub side: Rgb,
    pub group: Rgb,
    pub control: Rgb,
    pub line: Rgb,
    pub text: Rgb,
    pub second_text: Rgb,
    pub accent: Rgb,
    pub on_accent: Rgb,
    pub accent_ink: Rgb,
}

fn ink(bg: Rgb) -> Rgb {
    if contrast([0; 3], bg) > contrast([255; 3], bg) {
        [0; 3]
    } else {
        [255; 3]
    }
}

impl Look {
    pub fn resolve(id: &str, dark: bool, window: &str, accent: &str) -> Self {
        let t = find_or_default(id)
            .filter(|t| t.dark == dark)
            .or_else(|| find(if dark { DEFAULT } else { "silver" }))
            .expect("shipped fallback look");
        let p = &t.palette;
        let colour = |s: &str| rgb(s).expect("validated theme colour");
        let mut l = Self {
            window: colour(&p.bg_deep),
            side: colour(&p.bg_surface),
            group: colour(&p.bg_card),
            control: colour(&p.bg_elevated),
            line: colour(&p.line),
            text: colour(&p.text_primary),
            second_text: colour(&p.text_secondary),
            accent: colour(&p.accent),
            on_accent: colour(&p.on_accent),
            accent_ink: colour(&p.accent),
        };
        if let Some(w) = rgb(window) {
            l.window = w;
            l.text = ink(w);
            let mix = |a: Rgb, b: Rgb, pct: u32| {
                std::array::from_fn(|i| {
                    ((u32::from(a[i]) * (100 - pct) + u32::from(b[i]) * pct + 50) / 100) as u8
                })
            };
            let plane = |step| {
                let candidate = mix(w, l.text, step);
                if contrast(candidate, l.text) >= 4.5 {
                    candidate
                } else {
                    mix(w, l.text.map(|c| 255 - c), step)
                }
            };
            l.side = plane(6);
            l.group = plane(10);
            l.control = plane(14);
            l.line = mix(w, l.text, 24);
            l.second_text = mix(w, l.text, 80);
            if !l.readable(l.second_text) {
                l.second_text = l.text
            }
        }
        if let Some(a) = rgb(accent) {
            l.accent = a;
            l.on_accent = ink(a);
        }
        l.accent_ink = if l.readable(l.accent) {
            l.accent
        } else {
            l.text
        };
        l
    }

    /// Whether the window is a dark one: its text is the light ink.
    pub fn is_dark(&self) -> bool {
        contrast(self.text, [0; 3]) > contrast(self.text, [255; 3])
    }

    /// The least a window's ground may be solid, in percent: what its text, second text and
    /// accent lettering need to stay at 4.5:1 over the worst wallpaper there can be.
    pub fn least_solid(&self) -> i64 {
        let behind = if self.is_dark() { 255.0 } else { 0.0 };
        (1..100)
            .find(|percent| {
                let a = f64::from(*percent) / 100.0;
                let ground = self.window.map(|c| (f64::from(c) * a + behind * (1.0 - a)).round() as u8);
                [self.text, self.second_text, self.accent_ink].iter().all(|ink| contrast(*ink, ground) >= 4.5)
            })
            .map_or(100, i64::from)
    }

    pub fn readable(&self, colour: Rgb) -> bool {
        [self.window, self.side, self.group, self.control]
            .iter()
            .all(|bg| contrast(colour, *bg) >= 4.5)
    }
}

// Slint's global is a different Rust type in each generated window.
#[macro_export]
macro_rules! apply_look {
    ($mode:expr, $look:expr) => {{
        let m = $mode;
        let look = $look;
        let c = |[r, g, b]: [u8; 3]| $crate::slint::Color::from_rgb_u8(r, g, b);
        m.set_look_window(c(look.window));
        m.set_look_side(c(look.side));
        m.set_look_group(c(look.group));
        m.set_look_control(c(look.control));
        m.set_look_line(c(look.line));
        m.set_look_text(c(look.text));
        m.set_look_second_text(c(look.second_text));
        m.set_look_accent(c(look.accent));
        m.set_look_on_accent(c(look.on_accent));
        m.set_look_accent_ink(c(look.accent_ink));
        m.set_has_look(true);
    }};
}

pub use crate::apply_look;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalogue_and_legacy_ids() {
        assert_eq!(all().len(), 8);
        for (old, new) in [
            ("first-light", "midnight"),
            ("lake", "midnight"),
            ("nightfall", "dusk"),
            ("bridge", "graphite"),
        ] {
            assert_eq!(find(old).unwrap().id, new);
        }
        assert!(find("unknown").is_none());
    }

    #[test]
    fn every_look_meets_the_floor_on_every_surface() {
        for t in all() {
            let l = Look::resolve(&t.id, t.dark, "", "");
            assert!(
                l.readable(l.text) && l.readable(l.second_text) && l.readable(l.accent),
                "{}",
                t.id
            );
            assert!(contrast(l.accent, l.on_accent) >= 4.5);
            assert_eq!(Look::resolve(&t.id, t.dark, "#ÿÿÿ", "no"), l);
        }
    }

    /// 95 is where every window starts, so every look must allow it.
    #[test]
    fn a_look_says_how_solid_it_must_stay() {
        for t in all() {
            let l = Look::resolve(&t.id, t.dark, "", "");
            assert_eq!(l.is_dark(), t.dark, "{}", t.id);
            let least = l.least_solid();
            assert!((20..=95).contains(&least), "{}: {least}", t.id);
        }
        // Mid-grey has nothing to spare.
        assert!(Look::resolve("dusk", true, "#767676", "").least_solid() >= 99);
    }

    #[test]
    fn custom_surfaces_keep_ink_on_both_sides_of_the_crossover() {
        for i in 0..=255 {
            let hex = format!("#{i:02X}{i:02X}{i:02X}");
            let l = Look::resolve("dusk", true, &hex, &hex);
            assert_eq!(l.window, [i; 3]);
            assert!(l.readable(l.text) && l.readable(l.second_text) && l.readable(l.accent_ink));
            assert!(contrast(l.accent, l.on_accent) >= 4.5);
        }
    }
}
