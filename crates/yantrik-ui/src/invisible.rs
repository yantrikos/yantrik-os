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

use crate::invisible_tables as tables;

/// Whether `c` is drawn as nothing (or as a blank), or reorders its neighbours.
pub(crate) fn is_invisible(c: char) -> bool {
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

/// Whether `c` is in the general category `Cf` (UCD 14.0.0). This is the narrow set: the callers
/// that *refuse* a name read it, so an emoji with a variation selector is an ordinary name there.
pub(crate) fn is_format_char(c: char) -> bool {
    in_table(c, tables::FORMAT)
}

/// Whether `c` is a combining mark: general category `Mn` or `Me` (UCD 14.0.0, all blocks). A mark
/// is drawn, so one hides nothing; a long run of them paints over the lines around it, which is
/// why a card escapes every mark that follows another (review of #1449).
pub(crate) fn is_combining_mark(c: char) -> bool {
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
    use super::{is_combining_mark, is_format_char, is_invisible};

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
}
