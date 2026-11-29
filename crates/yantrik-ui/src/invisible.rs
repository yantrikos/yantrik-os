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

/// Whether `c` is a combining mark (`Mn` or `Me`) from the blocks that stack above and below a
/// base character: the combining diacritics and their extensions and supplement, the Cyrillic,
/// Hebrew, Arabic, Syriac and Thai marks, the marks for symbols, the kana voicing marks and the
/// half marks. A mark is drawn, so one hides nothing; a long run of them paints over the lines
/// around it, which is why a card escapes all but the first (review of #1449).
pub(crate) fn is_combining_mark(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05C7
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x06D6..=0x06ED
            | 0x0711
            | 0x0730..=0x074A
            | 0x07A6..=0x07B0
            | 0x0E31
            | 0x0E34..=0x0E3A
            | 0x0E47..=0x0E4E
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0x2DE0..=0x2DFF
            | 0x3099..=0x309A
            | 0xA66F..=0xA672
            | 0xA674..=0xA67D
            | 0xFE20..=0xFE2F
    )
}

#[cfg(test)]
mod tests {
    use super::{is_combining_mark, is_invisible};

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
        for c in ['a', ' ', 'é', '\u{301}', '中', '\u{1f600}', '\u{2801}'] {
            assert!(!is_invisible(c), "{c:?}");
        }
    }
}
