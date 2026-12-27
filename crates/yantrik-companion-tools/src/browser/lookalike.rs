//! A search whose letters are not all what they seem (#2049).
//!
//! "lake" with a Cyrillic or an Armenian letter reads as "lake" on the card, and every letter that can be written in several
//! ways carries a bit of something else to whoever gets the search (reviews of #2074). So named here is what a word may hold,
//! not what is dangerous. The words are taken to be in the normal form NFKC, in which full-width letters, ligatures and Roman
//! numerals are the plain ones.

use unicode_script::{Script, UnicodeScript};
use yantrik_invisible::is_combining_mark;

/// Whether a word of `text` holds a letter, a digit or a symbol that need not be what it looks like.
///
/// - A word with Latin letters holds only those that languages are written with, digits, marks, Chinese, Japanese and Korean
///   letters, and one small Greek letter with a shape of its own, as science writes them ("TGFβ").
/// - Any other word is in one script that is in use today; Chinese characters go with kana and with Korean.
/// - Digits in a word are of one kind.
/// - Beside a Latin letter stands no symbol that could be taken for one.
pub(super) fn may_deceive(text: &str) -> bool {
    symbol_as_letter(text)
        || text.split(|c: char| !c.is_alphanumeric() && !is_combining_mark(c)).filter(|w| !w.is_empty()).any(|word| {
            let fits = if word.chars().any(|c| c.script() == Script::Latin) { latin_word(word) } else { word_of_one_script(word) };
            !fits || kinds_of_digits(word) > 1
        })
}

fn latin_word(word: &str) -> bool {
    let greek = word.chars().filter(|&c| has_a_greek_shape(c)).count();
    let allowed = |c: char| c.is_ascii_digit() || is_latin(c) || is_east_asian(c) || has_a_greek_shape(c) || is_combining_mark(c);
    greek <= 1 && word.chars().all(allowed) && !dots_a_dot(word)
}

fn word_of_one_script(word: &str) -> bool {
    let mut of_the_word = None;
    word.chars().all(|c| match c.script() {
        Script::Inherited => true,
        // Digits; the long mark of kana and the stretch of Arabic. No other letter without a script.
        Script::Common => c.is_ascii_digit() || matches!(c, '\u{30fc}' | '\u{640}'),
        // The letters of old books look like those of today, and no language is written with them now.
        Script::Cyrillic if !matches!(c, '\u{400}'..='\u{45f}' | '\u{48a}'..='\u{52f}') => false,
        script => {
            let family = match script {
                Script::Hiragana | Script::Katakana | Script::Bopomofo | Script::Hangul => Script::Han,
                other => other,
            };
            script.is_recommended() && *of_the_word.get_or_insert(family) == family
        }
    })
}

/// How many kinds of digits stand in `word`: 0 to 9, Arabic, Persian, Indian and so on. Each kind is in a row of its own.
fn kinds_of_digits(word: &str) -> usize {
    let mut rows: Vec<u32> = word.chars().filter(|c| c.is_numeric() && c.script() != Script::Han).map(|c| c as u32 >> 4).collect();
    rows.sort_unstable();
    rows.dedup();
    rows.len()
}

/// The Latin letters languages are written with. Left out of these blocks are the ones drawn like another letter or two:
/// the digraphs, the clicks ("ǀ", "ǃ"), wynn, iota, long s; and all phonetic letters and small capitals.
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
        if !is_combining_mark(c) {
            under = c;
        }
        unseen
    })
}

/// Whether a symbol stands where a letter could: between two Latin letters any but the middle dot and an arrow, and beside one
/// any that is not written there ("℮very", "│ike").
fn symbol_as_letter(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    chars.iter().enumerate().any(|(at, &c)| {
        if c.is_ascii() || c.is_alphanumeric() || c.is_whitespace() || is_combining_mark(c) {
            return false;
        }
        let before = chars[..at].iter().rev().find(|&&b| !is_combining_mark(b)).is_some_and(|&b| is_latin(b));
        let after = chars.get(at + 1).is_some_and(|&a| is_latin(a));
        match (before, after) {
            (true, true) => !matches!(c, '·' | '\u{2190}'..='\u{2193}'),
            (false, false) => false,
            _ => !stands_beside_a_word(c),
        }
    })
}

/// Punctuation, currencies, arrows, notes, common mathematics and emoji.
fn stands_beside_a_word(c: char) -> bool {
    matches!(c as u32,
        0x00A1..=0x00BF | 0x00D7 | 0x00F7 | 0x2020..=0x2026 | 0x2030..=0x203B | 0x20A0..=0x20CF | 0x2190..=0x21FF | 0x221A | 0x221E | 0x2248 | 0x2260 | 0x2264 | 0x2265
        | 0x2600..=0x27BF | 0x3001..=0x3003 | 0x3008..=0x3011 | 0x30FB | 0xFE0F | 0x1F000..=0x1FAFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_that_nobody_can_tell_from_another_is_found() {
        let one_foreign_letter = [
            "l\u{430}ke", "bird\u{455}", "\u{41d}ouse", "\u{39f}range", "w\u{3bf}rd", "\u{251}pple", "l\u{430}\u{301}ke", "see the w\u{430}ter", "\u{3b1}\u{3b2}lake", "b\u{2170}rds", "s\u{217c}eep",
            "sin\u{261}", "\u{1d0f}n", "\u{1d21}ater", "si\u{1d22}e", "\u{570}ouse", "\u{57d}nder", "\u{2c9f}n", "\u{475}ery", "bi\u{ab75}d",
        ];
        // A click, a wynn, two letters in one, a long s; a dot on a dot; a stroke of Korean.
        let of_its_own_block = ["s\u{1c0}eep", "\u{1bf}ond", "a\u{1f3}e", "i\u{17f}", "bi\u{307}rd", "s\u{1175}eep"];
        // No Latin letter at all: "house" in four scripts, in small capitals, in Coptic, Cherokee and Lisu; two kinds of digits.
        let of_many_scripts = [
            "\u{570}\u{3bf}\u{1d1c}\u{455}\u{435}", "\u{1d0f}\u{274}", "\u{43e}\u{3bf}", "\u{585}\u{43e}", "\u{2c9f}\u{2ca3}", "\u{13a2}\u{13da}", "\u{a4e1}\u{a4f3}", "19\u{966}5", "\u{661}\u{6f2}", "\u{1c82}\u{43d}", "\u{475}\u{430}\u{441}",
        ];
        let symbols = ["s\u{2502}eep", "\u{212e}very", "th\u{212e}", "\u{237a}pple", "b\u{a1}rds", "\u{222a}S"];
        for bad in one_foreign_letter.iter().chain(&of_its_own_block).chain(&of_many_scripts).chain(&symbols) {
            assert!(may_deceive(bad), "{bad}");
        }
    }

    #[test]
    fn a_word_as_its_language_writes_it_is_not() {
        for ok in [
            "birds on the water",
            "\u{41f}\u{443}\u{442}\u{438}\u{43d} news",
            "\u{3ac}\u{3bd}\u{3b8}\u{3c1}\u{3c9}\u{3c0}\u{3bf}\u{3c2}",
            "IP-\u{430}\u{434}\u{440}\u{435}\u{441} 100\u{43c}",
            "TGF\u{3b2} and NF\u{3ba}B, 5 \u{3bc}m, \u{3b1}-helix",
            "Stra\u{df}e, \u{131}\u{15f}\u{131}k, \u{141}\u{f3}d\u{17a}, Az\u{259}rbaycan, \u{1eb9}\u{301}k\u{1ecd}\u{301}",
            "ti\u{1ebf}ng Vi\u{1ec7}t",
            "\u{4e2d}\u{6587}abc iPhone\u{306e}\u{4fa1}\u{683c} PC\u{bc29}",
            "\u{30e9}\u{30fc}\u{30e1}\u{30f3}\u{306e}\u{4f5c}\u{308a}\u{65b9} 3\u{767e}\u{5186}",
            "\u{c11c}\u{c6b8} \u{b0a0}\u{c528}",
            "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645} \u{661}\u{662}",
            "\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940} \u{967}\u{968}",
            "\u{5e9}\u{5dc}\u{5d5}\u{5dd}",
            "2026 \u{a1}Hola! \u{ab}Paris\u{bb} \u{20ac}5 A\u{2192}B col\u{b7}lecci\u{f3} I \u{2764}\u{fe0f} NY \u{b0}C",
        ] {
            assert!(!may_deceive(ok), "{ok}");
        }
    }
}
