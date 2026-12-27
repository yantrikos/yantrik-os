//! A word whose letters are not all what they seem.

/// Whether a word of `text` with Latin letters holds a letter that need not be what it looks like: "lake" with a Cyrillic or
/// an Armenian letter reads as "lake", and each such letter could carry a bit of something else (reviews of #2074).
///
/// Named is what such a word may hold, not what is dangerous: Latin letters as languages write them, digits, marks, Chinese,
/// Japanese and Korean letters, and one small Greek letter with a shape of its own, as science writes them ("TGFβ"). A word
/// without Latin letters is in its own script and is not looked at, except that its digits are of one kind. `text` is taken
/// to be in the normal form NFKC, in which full-width letters, ligatures and Roman numerals are the plain ones.
pub fn mixes_lookalikes(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && !crate::is_combining_mark(c)).any(|word| {
        if !word.chars().any(is_latin) {
            return word.chars().any(|c| c.is_ascii_digit()) && word.chars().any(|c| c.is_numeric() && !c.is_ascii());
        }
        let greek = word.chars().filter(|&c| has_a_greek_shape(c)).count();
        let allowed = |c: char| c.is_ascii_digit() || is_latin(c) || is_east_asian(c) || has_a_greek_shape(c) || crate::is_combining_mark(c);
        greek > 1 || !word.chars().all(allowed) || dots_a_dot(word)
    })
}

/// The Latin letters languages are written with. Left out of these blocks are the ones drawn like another letter or two:
/// the digraphs, the clicks ("ǀ", "ǃ"), wynn, iota, long s.
fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(c as u32,
            0x00C0..=0x00D6 | 0x00D8..=0x00F6 | 0x00F8..=0x0131 | 0x0134..=0x013E | 0x0141..=0x0148 | 0x014A..=0x017E
            | 0x01A0 | 0x01A1 | 0x01AF | 0x01B0 | 0x01CD..=0x01DC | 0x01DE..=0x01EF | 0x01F4 | 0x01F5 | 0x01F8..=0x021B | 0x021E | 0x021F
            | 0x0226..=0x0233 | 0x1E00..=0x1E99 | 0x1E9E | 0x1EA0..=0x1EF9)
        // Azerbaijani, Hausa, Ewe and others.
        || matches!(c, 'Ə' | 'ə' | 'Ɓ' | 'ɓ' | 'Ɗ' | 'ɗ' | 'Ƙ' | 'ƙ' | 'Ƴ' | 'ƴ' | 'Ɛ' | 'ɛ' | 'Ɔ' | 'ɔ' | 'Ɣ' | 'ɣ' | 'Ɲ' | 'ɲ')
}

/// Kana, Chinese characters and Korean syllables, twice as wide as a Latin letter. Not the single Korean letters, of which
/// one is a plain stroke and one a ring.
fn is_east_asian(c: char) -> bool {
    matches!(c as u32, 0x3005 | 0x3041..=0x3096 | 0x30A1..=0x30FA | 0x30FC | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7A3 | 0x20000..=0x3134F)
}

fn has_a_greek_shape(c: char) -> bool {
    matches!(c, 'α'..='θ' | 'κ'..='μ' | 'ξ' | 'π' | 'σ' | 'τ' | 'φ'..='ω')
}

/// A dot above a letter that has one is not seen.
fn dots_a_dot(word: &str) -> bool {
    let mut under = ' ';
    word.chars().any(|c| {
        let unseen = c == '\u{307}' && matches!(under, 'i' | 'j' | '\u{12f}' | '\u{1ecb}' | '\u{1e2d}');
        if !crate::is_combining_mark(c) {
            under = c;
        }
        unseen
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_with_a_foreign_letter_that_nobody_can_tell_is_found() {
        let first_review = ["l\u{430}ke", "bird\u{455}", "\u{41d}ouse", "\u{39f}range", "w\u{3bf}rd", "\u{251}pple", "l\u{430}\u{301}ke", "see the w\u{430}ter", "\u{3b1}\u{3b2}lake"];
        // Any script and any block, not two of them.
        let second_review = ["b\u{2170}rds", "s\u{217c}eep", "sin\u{261}", "\u{1d0f}n", "\u{1d21}ater", "si\u{1d22}e", "\u{570}ouse", "\u{57d}nder", "\u{2c9f}n", "\u{475}ery", "bi\u{ab75}d"];
        // A click, a wynn, two letters in one, a long s; a dot on a dot; a stroke of Korean; two kinds of digits.
        let near = ["s\u{1c0}eep", "\u{1bf}ond", "a\u{1f3}e", "i\u{17f}", "bi\u{307}rd", "s\u{1175}eep", "19\u{966}5"];
        for bad in first_review.iter().chain(&second_review).chain(&near) {
            assert!(mixes_lookalikes(bad), "{bad}");
        }
    }

    #[test]
    fn a_word_as_its_language_writes_it_is_not() {
        for ok in [
            "birds on the water",
            "\u{41f}\u{443}\u{442}\u{438}\u{43d} news",
            "IP-\u{430}\u{434}\u{440}\u{435}\u{441}",
            "TGF\u{3b2}",
            "NF\u{3ba}B",
            "5 \u{3bc}m laser",
            "\u{3b1}-helix",
            "Stra\u{df}e",
            "\u{131}\u{15f}\u{131}k",
            "100\u{43c}",
            "\u{4e2d}\u{6587}abc",
            "iPhone\u{306e}\u{4fa1}\u{683c}",
            "PC\u{bc29}",
            "ti\u{1ebf}ng Vi\u{1ec7}t",
            "Az\u{259}rbaycan",
            "\u{1eb9}\u{301}k\u{1ecd}\u{301}",
            "\u{141}\u{f3}d\u{17a}",
            "2026",
            "\u{665}\u{660}",
            "\u{967}\u{968}",
        ] {
            assert!(!mixes_lookalikes(ok), "{ok}");
        }
    }
}
