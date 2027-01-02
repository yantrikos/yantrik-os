//! The look as one line, for the two programs the shell starts beside itself: the lock client takes
//! it as an argument, the window switcher reads it from a file. They have no settings of their own
//! and work nothing out: the shell did.
//!
//! `dark|light icon-style plate lock-veil` and then twenty-two colours as `#rrggbb`, in `__look_colours!`'s order.

pub type Rgb = [u8; 3];

/// How many colours a line has.
pub const COLOURS: usize = 22;

#[derive(Debug, Clone, PartialEq)]
pub struct LookLine {
    pub dark: bool,
    /// 0 colourful, 1 plain, 2 the accent (`ThemeMode.icon-style`).
    pub icon_style: i32,
    /// How solid bars and plates are, 0 to 1.
    pub plate: f32,
    /// How much of its tint lies over the lock's picture, 0 to 1.
    pub lock_veil: f32,
    pub colours: [Rgb; COLOURS],
}

impl LookLine {
    /// None for anything that is not a whole line: the program then keeps its own dark look.
    pub fn read(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let dark = match words.next()? {
            "dark" => true,
            "light" => false,
            _ => return None,
        };
        let icon_style = words.next()?.parse().ok().filter(|i| (0..=2).contains(i))?;
        let mut part = || words.next()?.parse().ok().filter(|p| (0.0..=1.0).contains(p));
        let (plate, lock_veil) = (part()?, part()?);
        let mut colours = [[0; 3]; COLOURS];
        for colour in &mut colours {
            let hex = words.next()?.strip_prefix('#')?;
            if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let n = u32::from_str_radix(hex, 16).ok()?;
            *colour = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        }
        words.next().is_none().then_some(Self { dark, icon_style, plate, lock_veil, colours })
    }

    pub fn write(&self) -> String {
        let mut line = format!("{} {} {:.3} {:.3}", if self.dark { "dark" } else { "light" }, self.icon_style, self.plate, self.lock_veil);
        for [r, g, b] in self.colours {
            line += &format!(" #{r:02x}{g:02x}{b:02x}");
        }
        line
    }
}

/// The colours in their order, each with how `ThemeMode` is asked for it and told it.
#[doc(hidden)]
#[macro_export]
macro_rules! __look_colours {
    ($do:ident, $mode:expr, $with:expr) => {
        $crate::$do!($mode, $with, [
            get_look_window set_look_window, get_look_side set_look_side, get_look_group set_look_group,
            get_look_control set_look_control, get_look_line set_look_line, get_look_text set_look_text,
            get_look_second_text set_look_second_text, get_look_accent set_look_accent,
            get_look_on_accent set_look_on_accent, get_look_accent_ink set_look_accent_ink,
            get_ink_y set_ink_y, get_ink_needs_you set_ink_needs_you, get_ink_mind set_ink_mind,
            get_ink_success set_ink_success, get_ink_danger set_ink_danger, get_ink_warning set_ink_warning,
            get_ink_grade set_ink_grade, get_ink_amber set_ink_amber, get_ink_cyan set_ink_cyan,
            get_ink_purple set_ink_purple, get_lock_ink set_lock_ink, get_lock_tint set_lock_tint
        ])
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __look_read {
    ($mode:expr, $with:expr, [$($get:ident $set:ident),+]) => {
        [$({ let c = $mode.$get(); [c.red(), c.green(), c.blue()] }),+]
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __look_write {
    ($mode:expr, $with:expr, [$($get:ident $set:ident),+]) => {{
        let mut colours = $with.iter();
        $({
            let [r, g, b] = *colours.next().expect("one each");
            $mode.$set($crate::look_line::Color::from_rgb_u8(r, g, b));
        })+
    }};
}

#[doc(hidden)]
pub use slint::Color;

/// What a window's `ThemeMode` says, as a [`LookLine`]. Slint's global is another type in every
/// program, so this and its other half are macros.
#[macro_export]
macro_rules! look_of {
    ($mode:expr) => {{
        let m = $mode;
        $crate::look_line::LookLine {
            dark: m.get_dark(),
            icon_style: m.get_icon_style(),
            plate: m.get_plate(),
            lock_veil: m.get_lock_veil(),
            colours: $crate::__look_colours!(__look_read, m, ()),
        }
    }};
}

/// Put a [`LookLine`] on a window's `ThemeMode`.
#[macro_export]
macro_rules! wear_look {
    ($mode:expr, $line:expr) => {{
        let m = $mode;
        let line: &$crate::look_line::LookLine = $line;
        m.set_dark(line.dark);
        m.set_icon_style(line.icon_style);
        m.set_plate(line.plate);
        m.set_lock_veil(line.lock_veil);
        $crate::__look_colours!(__look_write, m, line.colours);
        m.set_has_look(true);
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> LookLine {
        LookLine { dark: false, icon_style: 1, plate: 0.95, lock_veil: 0.74, colours: std::array::from_fn(|i| [i as u8, 255, 16 * (i % 16) as u8]) }
    }

    #[test]
    fn a_line_says_the_same_look_again() {
        assert_eq!(LookLine::read(&some().write()), Some(some()));
    }

    #[test]
    fn anything_else_is_no_look() {
        let line = some().write();
        for bad in [
            "",
            "dark",
            "dark 1 0.9",
            &line.replace("light", "grey"),
            &line.replace("0.950", "NaN"),
            &line[..line.len() - 1],
            &format!("{line} #000000"),
            &line.replacen('#', "", 1),
            &line.replacen(" 1 ", " 7 ", 1),
        ] {
            assert_eq!(LookLine::read(bad), None, "{bad}");
        }
    }
}
