//! What a slide may look like: the five themes and the six layouts, by name. Colours and words
//! only; `slide_page.slint` draws them.

pub type Rgb = (u8, u8, u8);

/// The theme's own mark, by the number the page knows it under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A bar down the left edge.
    Edge = 0,
    /// A short bar over the title.
    Bar = 1,
    /// A thin line along the foot.
    Horizon = 2,
    /// A block hanging from the top edge, and a wide one on the title slide.
    Block = 3,
    /// A heavy rule across the top.
    Rule = 4,
}

/// One ground and what is written on it.
#[derive(Clone, Copy, Debug)]
pub struct Ground {
    pub ground: Rgb,
    pub words: Rgb,
    pub second: Rgb,
    /// The mark's colour.
    pub accent: Rgb,
}

/// A slide theme as plain numbers, so the table can live beside the deck rather than inside the
/// window. The view turns one of these into the screen's `PresentTheme`.
#[derive(Clone, Copy, Debug)]
pub struct ThemeSpec {
    pub name: &'static str,
    /// The number a build before these themes reads for it: the nearest of its five.
    pub old: usize,
    pub page: Ground,
    /// The title slide, and the statement where `picture` is set.
    pub cover: Ground,
    /// A point's head.
    pub head: Rgb,
    /// A card's ground.
    pub card: Rgb,
    /// The line under a title, if the theme has one.
    pub line: Option<Rgb>,
    pub mark: Mark,
    /// The title slide's words are centred.
    pub centred: bool,
    /// The person's wallpaper is the ground of the title and statement slides.
    pub picture: bool,
}

const fn rgb(hex: u32) -> Rgb {
    ((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const NIGHT: Ground = Ground { ground: rgb(0x0c1120), words: rgb(0xf7f3ea), second: rgb(0xb9bfd0), accent: rgb(0xffab6e) };
const CLEAN: Ground = Ground { ground: rgb(0xffffff), words: rgb(0x121c33), second: rgb(0x525e75), accent: rgb(0x1d5fd8) };
const INK: Ground = Ground { ground: rgb(0xececea), words: rgb(0x0a0a0a), second: rgb(0x484848), accent: rgb(0x0a0a0a) };

/// Paper first: a new deck's.
pub const THEMES: [ThemeSpec; 5] = [
    ThemeSpec {
        name: "Paper",
        old: 1,
        page: Ground { ground: rgb(0xfffdfa), words: rgb(0x1c2033), second: rgb(0x565b6e), accent: rgb(0xe87939) },
        cover: Ground { ground: rgb(0x1c2033), words: rgb(0xfffdfa), second: rgb(0xd5d6de), accent: rgb(0xe87939) },
        head: rgb(0xad4a10),
        card: rgb(0xf8eee1),
        line: Some(rgb(0xd3d3d5)),
        mark: Mark::Edge,
        centred: true,
        picture: false,
    },
    ThemeSpec {
        name: "Night",
        old: 0,
        page: NIGHT,
        cover: NIGHT,
        head: rgb(0xffb983),
        card: rgb(0x1a2238),
        line: None,
        mark: Mark::Bar,
        centred: false,
        picture: false,
    },
    ThemeSpec {
        name: "Dawn",
        old: 4,
        page: Ground { ground: rgb(0x171626), words: rgb(0xfff8f0), second: rgb(0xd2cddb), accent: rgb(0xf7a8a0) },
        cover: Ground { ground: rgb(0x171626), words: rgb(0xfff8f0), second: rgb(0xe9e2e6), accent: rgb(0xffc59a) },
        head: rgb(0xffb9a6),
        card: rgb(0x272438),
        line: None,
        mark: Mark::Horizon,
        centred: false,
        picture: true,
    },
    ThemeSpec {
        name: "Clean",
        old: 1,
        page: CLEAN,
        cover: CLEAN,
        head: rgb(0x1b57c6),
        card: rgb(0xeaf1fe),
        line: Some(rgb(0xd6dbe5)),
        mark: Mark::Block,
        centred: false,
        picture: false,
    },
    ThemeSpec {
        name: "Ink",
        old: 1,
        page: INK,
        cover: INK,
        head: rgb(0x0a0a0a),
        card: rgb(0xfbfbfa),
        line: None,
        mark: Mark::Rule,
        centred: false,
        picture: false,
    },
];

/// The chosen theme, whatever number it is held under.
pub fn theme_spec(index: usize) -> &'static ThemeSpec {
    &THEMES[index % THEMES.len()]
}

/// A theme by its name, in any case.
pub fn theme_named(name: &str) -> Option<usize> {
    THEMES.iter().position(|t| t.name.eq_ignore_ascii_case(name.trim()))
}

/// The theme nearest to the number a build before these wrote: Slate, Paper, Ink, Sand, Plum.
pub fn theme_of_old(number: usize) -> usize {
    match number % 5 {
        1 | 3 => 0,
        _ => 1,
    }
}

/// One layout: its name for a Mind, its name for a person, and when to use it.
pub struct LayoutSpec {
    pub name: &'static str,
    pub label: &'static str,
    pub when: &'static str,
}

/// The layouts `slide_page.slint` draws, by the number a deck file holds. Anything outside this is
/// clamped on load rather than drawn as a blank slide nobody chose.
pub const LAYOUTS: [LayoutSpec; 6] = [
    LayoutSpec { name: "title", label: "Title", when: "the first slide, or a closing one" },
    LayoutSpec { name: "points", label: "Title and points", when: "two to five short lines; `Head: text` shows its head in colour" },
    LayoutSpec { name: "columns", label: "Two columns", when: "two sides to compare; a blank line in the body starts the right one" },
    LayoutSpec { name: "statement", label: "Statement", when: "one sentence to remember, given as the title; the body empty or one line" },
    LayoutSpec { name: "cards", label: "Cards", when: "two to four things of equal weight, one `Head: text` line each" },
    LayoutSpec { name: "picture", label: "Picture beside text", when: "a few words beside a picture, the person's wallpaper until they choose one" },
];

pub const LAYOUT_COUNT: i32 = LAYOUTS.len() as i32;
pub const TITLE: i32 = 0;
pub const POINTS: i32 = 1;
pub const COLUMNS: i32 = 2;
pub const CARDS: i32 = 4;
pub const PICTURE: i32 = 5;

/// A layout as a caller names it: by name, or by the number a deck file holds.
pub fn layout_named(asked: &str) -> Result<i32, String> {
    let asked = asked.trim();
    let by_name = LAYOUTS.iter().position(|l| l.name.eq_ignore_ascii_case(asked)).map(|at| at as i32);
    by_name.or_else(|| asked.parse().ok().filter(|n| (0..LAYOUT_COUNT).contains(n))).ok_or_else(|| {
        let names: Vec<&str> = LAYOUTS.iter().map(|l| l.name).collect();
        format!("`layout` must be one of {}", names.join(", "))
    })
}

/// The layouts for a caller who has to choose one: each name with when to use it.
pub fn layouts_said() -> String {
    LAYOUTS.iter().map(|l| format!("{}: {}", l.name, l.when)).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contrast::ratio;

    /// Words on every ground they are ever drawn on, at 4.5 to 1 or better. The picture under a
    /// cover is `pictures`' to keep.
    #[test]
    fn every_word_on_every_theme_can_be_read() {
        for t in THEMES {
            let pairs = [
                ("words", t.page.words, t.page.ground),
                ("second words", t.page.second, t.page.ground),
                ("a head", t.head, t.page.ground),
                ("words on a card", t.page.words, t.card),
                ("a head on a card", t.head, t.card),
                ("cover words", t.cover.words, t.cover.ground),
                ("cover second words", t.cover.second, t.cover.ground),
            ];
            let least = pairs.iter().map(|(what, ink, on)| (ratio(*ink, *on), *what)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
            println!("{}: least {:.2} to 1 ({})", t.name, least.0, least.1);
            assert!(least.0 >= 4.5, "{}: {} is {:.2}", t.name, least.1, least.0);
            // A mark is a shape, not a word.
            assert!(ratio(t.page.accent, t.page.ground) >= 2.5, "{}'s mark", t.name);
        }
    }

    #[test]
    fn a_layout_is_known_by_its_name_and_by_its_old_number() {
        assert_eq!(layout_named("cards"), Ok(CARDS));
        assert_eq!(layout_named(" Statement "), Ok(3));
        assert_eq!(layout_named("2"), Ok(COLUMNS));
        let err = layout_named("6").unwrap_err();
        assert!(LAYOUTS.iter().all(|l| err.contains(l.name)), "{err}");
    }

    #[test]
    fn a_theme_is_known_by_its_name_and_an_old_number_opens_as_the_nearest() {
        assert_eq!(theme_named("night"), Some(1));
        assert_eq!(theme_named("Slate"), None);
        let old = |n| theme_spec(theme_of_old(n)).name;
        assert_eq!([old(0), old(1), old(2), old(3), old(4), old(41)], ["Night", "Paper", "Night", "Paper", "Night", "Paper"]);
    }
}
