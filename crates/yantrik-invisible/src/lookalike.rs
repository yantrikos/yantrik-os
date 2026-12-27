//! Letters that pass for others.

/// The letter a lookalike is drawn as, for matching only: Cyrillic, Greek, Armenian and Cherokee
/// letters drawn as Latin ones, the dotless i, full-width Latin and digits, and the dots the card's
/// labels use. The text shown keeps its own letters — a caller writing in Russian is not rewritten —
/// and
/// only a span that spells one of the card's own phrases is replaced. One table for the card, the desk's check on the names minds
/// announce (`attention::verified_names`) and the words of a search.
pub fn skeleton_char(c: char) -> char {
    let folded = match c {
        'а' | 'А' | 'ɑ' | 'α' | 'Α' => 'a',
        'в' | 'В' | 'β' | 'Β' => 'b',
        'с' | 'С' | 'ϲ' | 'Ϲ' => 'c',
        'ԁ' => 'd',
        'г' | 'Г' => 'r',
        'е' | 'Е' | 'ё' | 'Ё' | 'ε' | 'Ε' => 'e',
        'һ' | 'н' | 'Н' => 'h',
        'і' | 'І' | 'ї' | 'Ї' | 'ι' | 'Ι' | 'ı' => 'i',
        'ј' | 'Ј' => 'j',
        'к' | 'К' | 'κ' | 'Κ' => 'k',
        'ӏ' => 'l',
        'м' | 'М' | 'μ' => 'm',
        // Greek eta is drawn like n; nu (lower case) like v, capital Nu like N.
        'η' | 'ո' | 'Ν' => 'n',
        'Η' => 'h',
        'ν' => 'v',
        'о' | 'О' | 'ο' | 'Ο' | 'σ' | 'օ' => 'o',
        'р' | 'Р' | 'ρ' | 'Ρ' => 'p',
        'ԛ' => 'q',
        'ѕ' | 'Ѕ' => 's',
        'т' | 'Т' | 'τ' | 'Τ' => 't',
        'υ' => 'u',
        'ԝ' => 'w',
        'х' | 'Х' | 'χ' | 'Χ' => 'x',
        'у' | 'У' | 'γ' | 'Υ' | 'Ү' | 'ү' | 'Ꭹ' => 'y',
        'ζ' | 'Ζ' => 'z',
        '•' | '‧' | '∙' | '⋅' => '·',
        '\u{FF21}'..='\u{FF3A}' => char::from_u32(c as u32 - 0xFF21 + 'a' as u32).unwrap_or(c),
        '\u{FF41}'..='\u{FF5A}' => char::from_u32(c as u32 - 0xFF41 + 'a' as u32).unwrap_or(c),
        '\u{FF10}'..='\u{FF19}' => char::from_u32(c as u32 - 0xFF10 + '0' as u32).unwrap_or(c),
        _ => c,
    };
    folded.to_ascii_lowercase()
}

/// Whether a word of `text` is Latin with letters of another script among its own that are drawn like Latin ones ("lаke" with a
/// Cyrillic а). Nobody sees which was written, so each such letter carries a bit (review of #2074). A word in one script is
/// none of this, and neither is one Greek small letter with a shape of its own, as science writes them ("TGFβ", "μm").
pub fn mixes_lookalikes(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && !crate::is_combining_mark(c)).any(|word| {
        let latin = word.chars().any(|c| c.is_ascii_alphabetic() || matches!(c, '\u{c0}'..='\u{24f}'));
        let passing = word.chars().filter(|&c| passes_for_latin(c)).count();
        let greek = word.chars().filter(|&c| has_a_greek_shape(c)).count();
        latin && (passing > 0 || greek > 1)
    })
}

fn passes_for_latin(c: char) -> bool {
    !c.is_ascii() && !matches!(c, '\u{c0}'..='\u{24f}') && !has_a_greek_shape(c) && skeleton_char(c).is_ascii_alphanumeric()
}

fn has_a_greek_shape(c: char) -> bool {
    matches!(c, 'α'..='θ' | 'κ'..='μ' | 'ξ' | 'π' | 'σ' | 'τ' | 'φ'..='ω')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_with_a_foreign_letter_that_nobody_can_tell_is_found() {
        for bad in ["l\u{430}ke", "bird\u{455}", "\u{41d}ouse", "\u{39f}range", "w\u{3bf}rd", "\u{251}pple", "\u{ff41}pple", "l\u{430}\u{301}ke", "see the w\u{430}ter", "\u{3b1}\u{3b2}lake"] {
            assert!(mixes_lookalikes(bad), "{bad}");
        }
    }

    #[test]
    fn a_word_in_one_script_and_a_letter_of_science_are_not() {
        for ok in ["birds on the water", "\u{41f}\u{443}\u{442}\u{438}\u{43d} news", "IP-\u{430}\u{434}\u{440}\u{435}\u{441}", "TGF\u{3b2}", "NF\u{3ba}B", "5 \u{3bc}m laser", "\u{3b1}-helix", "Stra\u{df}e", "\u{131}\u{15f}\u{131}k", "\u{ff41}\u{ff42}", "100\u{43c}", "\u{4e2d}\u{6587}abc", "caf\u{e9}"] {
            assert!(!mixes_lookalikes(ok), "{ok}");
        }
    }
}
