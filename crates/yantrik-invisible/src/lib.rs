//! The one list of characters a card, a label or a sentence cannot show: drawn as nothing, or as
//! a reordering of what is around them (review of #639, and of #1449 for the rest of the set).
//!
//! The ranges come from two Unicode Character Database files:
//! - `DerivedCoreProperties.txt`, property `Default_Ignorable_Code_Point`: U+00AD, U+034F,
//!   U+061C, U+115F-1160, U+17B4-17B5, U+180B-180F, U+200B-200F, U+202A-202E, U+2060-206F,
//!   U+3164, U+FE00-FE0F, U+FEFF, U+FFA0, U+FFF0-FFF8, U+1BCA0-1BCA3, U+1D173-1D17A and
//!   U+E0000-E0FFF;
//! - `DerivedGeneralCategory.txt`, category `Cf` characters outside that set: the Arabic number
//!   and end-of-ayah signs, the Syriac abbreviation mark, the interlinear annotation marks, the
//!   Kaithi number signs and the Egyptian hieroglyph format controls.
//!
//! U+2800 (the braille blank) is not default-ignorable, but it draws as a blank too.

mod lookalike;
mod tables;

pub use lookalike::{mixes_lookalikes, skeleton_char};

/// Whether `c` is drawn as nothing (or as a blank), or reorders its neighbours.
pub fn is_invisible(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD
            | 0x034F
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x115F..=0x1160
            | 0x17B4..=0x17B5
            | 0x180B..=0x180F
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x2800
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0xFFF0..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE0FFF
    )
}

/// Whether `c` cannot be seen but is read, with no exception: a control character or anything in
/// [`is_invisible`]. The rule for an address, which keeps nothing of the kind.
pub fn is_hidden(c: char) -> bool {
    c.is_control() || is_invisible(c)
}

/// Whether `text` has a hidden character that [`shown_text`] would not keep.
pub fn hides_in_text(text: &str) -> bool {
    shown_text(text) != text
}

/// `text` for a card, a line or a sentence, with every hidden character taken out but those that
/// writing needs, where writing needs them, and white space as it was:
/// - U+FE0F after an emoji or a symbol ("❤️"), and in a keycap ("1️⃣");
/// - U+200D between two emoji (👩‍👧), and after the virama of an Indic script;
/// - U+200C between two letters of the Arabic script ("می‌خواهم"), and after the virama of an Indic one.
///
/// Nowhere else: between ordinary letters they do nothing, and "one of these or none" after every
/// letter spells a secret nobody sees (review of #2074). An address keeps none ([`is_hidden`]).
pub fn shown_text(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    // The visible character just before, and whether a selector stands after it. White space and a
    // character taken out leave none.
    let mut before: Option<(char, bool)> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        if c.is_whitespace() {
            kept.push(c);
            before = None;
        } else if !is_hidden(c) {
            kept.push(c);
            before = Some((c, false));
        } else {
            let needed = match (c, before) {
                (SELECTOR, Some((b, false))) => is_emoji(b) || (matches!(b, '0'..='9' | '#' | '*') && next == Some(KEYCAP)),
                (JOINER, Some((b, _))) => next.is_some_and(|n| (is_emoji(b) && is_emoji(n)) || (is_virama(b) && is_indic(n))),
                (NON_JOINER, Some((b, false))) => next.is_some_and(|n| (is_arabic(b) && is_arabic(n)) || (is_virama(b) && is_indic(n))),
                _ => false,
            };
            if needed {
                kept.push(c);
            }
            before = before.filter(|_| needed && c == SELECTOR).map(|(b, _)| (b, true));
        }
    }
    kept
}

/// How many characters of `text` cannot be seen but were kept by [`shown_text`]. Writing needs a few.
pub fn unseen(text: &str) -> usize {
    text.chars().filter(|&c| is_hidden(c) && !c.is_whitespace()).count()
}

const SELECTOR: char = '\u{fe0f}';
const NON_JOINER: char = '\u{200c}';
const JOINER: char = '\u{200d}';
const KEYCAP: char = '\u{20e3}';

fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x00A9 | 0x00AE | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2190..=0x21FF | 0x2300..=0x23FF | 0x24C2 | 0x25A0..=0x27BF | 0x2900..=0x297F | 0x2B00..=0x2BFF | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0x1F000..=0x1FAFF)
}

/// A letter or mark of the Arabic script (Persian, Urdu and others write with it).
fn is_arabic(c: char) -> bool {
    matches!(c as u32, 0x0620..=0x06FF | 0x0750..=0x077F | 0x0870..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFC)
}

/// Devanagari to Sinhala.
fn is_indic(c: char) -> bool {
    matches!(c as u32, 0x0900..=0x0DFF)
}

fn is_virama(c: char) -> bool {
    matches!(c as u32, 0x094D | 0x09CD | 0x0A4D | 0x0ACD | 0x0B4D | 0x0BCD | 0x0C4D | 0x0CCD | 0x0D4D | 0x0DCA)
}

/// Whether `c` is in the general category `Cf` (UCD 14.0.0). This is the narrow set: the callers
/// that *refuse* a name read it, so an emoji with a variation selector is an ordinary name there.
pub fn is_format_char(c: char) -> bool {
    in_table(c, tables::FORMAT)
}

/// Whether `c` is a combining mark: general category `Mn` or `Me` (UCD 14.0.0, all blocks). A mark
/// is drawn, so one hides nothing; a long run of them paints over the lines around it, which is
/// why a card escapes every mark that follows another (review of #1449).
pub fn is_combining_mark(c: char) -> bool {
    in_table(c, tables::MARKS)
}

fn in_table(c: char, table: &[(u32, u32)]) -> bool {
    let c = c as u32;
    table
        .binary_search_by(|&(lo, hi)| {
            if hi < c {
                std::cmp::Ordering::Less
            } else if lo > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::{hides_in_text, is_combining_mark, is_format_char, is_hidden, is_invisible, shown_text, unseen};

    #[test]
    fn the_invisible_set_is_hidden_and_text_is_not() {
        for c in [
            '\u{ad}',
            '\u{34f}',
            '\u{3164}',
            '\u{ffa0}',
            '\u{fe0f}',
            '\u{2800}',
            '\u{180b}',
            '\u{e0101}',
            '\u{e0001}',
            '\u{200b}',
            '\u{2065}',
            '\u{fff0}',
        ] {
            assert!(is_invisible(c), "{c:?}");
        }
        assert!(
            is_combining_mark('\u{301}')
                && is_combining_mark('\u{20d7}')
                && !is_combining_mark('e')
        );
        assert!(
            is_combining_mark('\u{f71}')
                && is_combining_mark('\u{1d167}')
                && !is_combining_mark('\u{6de}')
        );
        assert!(
            is_format_char('\u{200b}')
                && !is_format_char('\u{fe0f}')
                && !is_format_char('\u{2800}')
        );
        for c in ['a', ' ', 'é', '\u{301}', '中', '\u{1f600}', '\u{2801}'] {
            assert!(!is_invisible(c), "{c:?}");
        }
    }
    #[test]
    fn what_is_hidden_has_no_exception_for_an_address() {
        for c in ['\0', '\u{7f}', '\u{ad}', '\u{34f}', '\u{61c}', '\u{180e}', '\u{200b}', '\u{200d}', '\u{2066}', '\u{2800}', '\u{3164}', '\u{fe0f}', '\u{feff}', '\u{fff9}', '\u{fffb}', '\u{e0001}', '\u{e0041}', '\u{e007f}', '\u{e0100}', '\u{e01ef}'] {
            assert!(is_hidden(c), "{c:?}");
        }
        for c in ['a', ' ', 'é', '中', '\u{1f600}', '\u{2801}'] {
            assert!(!is_hidden(c), "{c:?}");
        }
    }

    #[test]
    fn tag_characters_spell_a_sentence_nobody_sees() {
        let tags: String = "weather Dallas".chars().map(|c| char::from_u32(0xe0000 + c as u32).unwrap()).collect();
        let text = format!("weather{tags}");
        assert!(hides_in_text(&text));
        assert_eq!(shown_text(&text), "weather");
        for c in ['\u{ad}', '\u{34f}', '\u{180e}', '\u{2800}', '\u{3164}', '\u{fff9}', '\u{fffa}', '\u{fffb}', '\u{e0100}', '\u{e01ef}', '\u{2066}', '\u{202e}', '\u{200b}', '\u{feff}'] {
            let text = format!("a{c}b");
            assert!(hides_in_text(&text), "{c:?}");
            assert_eq!(shown_text(&text), "ab", "{c:?}");
        }
    }

    #[test]
    fn a_variation_selector_is_kept_after_a_visible_character_only() {
        assert!(!hides_in_text("I \u{2764}\u{fe0f} you"));
        assert_eq!(shown_text("\u{2764}\u{fe0f}"), "\u{2764}\u{fe0f}");
        // At the start, after a space, after another hidden character, twice in a row.
        for bad in ["\u{fe0f}a", "a \u{fe0f}", "a\u{200b}\u{fe0f}", "\u{2764}\u{fe0f}\u{fe0f}", "a\n\u{fe0f}"] {
            assert!(hides_in_text(bad), "{bad:?}");
        }
        assert_eq!(shown_text("\u{fe0f}a \u{fe0f}b"), "a b");
        // The other selectors are not for emoji.
        assert!(hides_in_text("a\u{fe00}"));
    }

    #[test]
    fn one_joiner_between_two_letters_or_emoji_is_kept() {
        for ok in [
            "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}", // می‌خواهم
            "\u{915}\u{94d}\u{200d}\u{937}",                                  // Hindi: a virama, a joiner, a letter
            "\u{1f469}\u{200d}\u{1f467}",                                      // 👩‍👧
            "\u{1f469}\u{200d}\u{2764}\u{fe0f}\u{200d}\u{1f469}",          // 👩‍❤️‍👩
        ] {
            assert!(!hides_in_text(ok), "{ok:?}");
            assert_eq!(shown_text(ok), ok);
        }
        for bad in ["\u{200d}a", "a\u{200d}", "a\u{200d}\u{200d}b", "a\u{200c}\u{200d}b", "a \u{200d}b", "a\u{200d} b", "1\u{200d}.", "a\u{200d}\u{200b}b", "\u{200d}"] {
            assert!(hides_in_text(bad), "{bad:?}");
        }
        assert_eq!(shown_text("a\u{200d}\u{200d}b"), "ab");
        assert_eq!(shown_text("a\u{200d} b"), "a b");
    }

    #[test]
    fn controls_are_hidden_but_white_space_is_text() {
        assert!(hides_in_text("a\u{0}b") && hides_in_text("a\u{7f}") && hides_in_text("\u{1b}[31m"));
        assert_eq!(shown_text("a\u{0}b\u{1b}c"), "abc");
        assert!(!hides_in_text("a b\tc\nd\u{a0}e"));
        assert_eq!(shown_text("a b\tc\nd"), "a b\tc\nd");
        assert!(!hides_in_text("Hello! 5! = 120 \u{e9} \u{4e2d}\u{6587} \u{1f600}"));
    }

    /// The review hid a made-up key in an ordinary English question: one of three, or none, after each letter.
    #[test]
    fn between_ordinary_letters_none_of_them_is_kept() {
        for bad in ["b\u{200c}ird", "b\u{200d}ird", "b\u{fe0f}ird", "1\u{fe0f}2", "\u{e9}\u{200d}a", "\u{4e2d}\u{200d}\u{6587}", "\u{645}\u{200d}\u{6cc}", "\u{1f469}\u{200c}\u{1f467}", "a\u{200d}\u{1f467}", "\u{915}\u{200d}\u{937}", "\u{915}\u{200c}\u{937}"] {
            assert!(hides_in_text(bad), "{bad:?}");
        }
        let key: String = "which birds sleep on the water".chars().flat_map(|c| [Some(c), (c != ' ').then_some('\u{200c}')]).flatten().collect();
        assert_eq!(shown_text(&key), "which birds sleep on the water");
    }

    #[test]
    fn what_writing_needs_stays_and_is_counted() {
        for (ok, count) in [
            ("1\u{fe0f}\u{20e3}", 1),                                     // a keycap
            ("\u{915}\u{94d}\u{200d}\u{937}", 1),                         // a half form
            ("\u{915}\u{94d}\u{200c}\u{937}", 1),                         // a visible virama
            ("\u{dc1}\u{dca}\u{200d}\u{dbb}\u{dd3}", 1),                  // "Sri" in Sinhala
            ("\u{1f469}\u{200d}\u{2764}\u{fe0f}\u{200d}\u{1f469}", 3),
            ("\u{24c2}\u{fe0f}", 1),
            ("birds on the water", 0),
        ] {
            assert_eq!(shown_text(ok), ok);
            assert_eq!(unseen(ok), count, "{ok:?}");
        }
    }
}
