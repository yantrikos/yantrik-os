//! From phonemes to the model's signs: Kokoro's table and the change from espeak-ng's IPA to Kokoro's signs.

/// The model's vocabulary: sign and number, as `config.json` of `hexgrad/Kokoro-82M` has it. Number 0 is the padding at both ends.
/// (The table that `yantrik-ml` had was wrong for most letters of the IPA: `æ`, `ɡ`, `ɪ`, `ɹ`, `ʃ` and more had other numbers.)
pub const VOCAB: &[(char, i64)] = &[
    (';', 1), (':', 2), (',', 3), ('.', 4), ('!', 5), ('?', 6), ('—', 9), ('…', 10), ('"', 11), ('(', 12), (')', 13), ('“', 14), ('”', 15), (' ', 16),
    ('\u{303}', 17), ('ʣ', 18), ('ʥ', 19), ('ʦ', 20), ('ʨ', 21), ('ᵝ', 22), ('\u{ab67}', 23), ('A', 24), ('I', 25), ('O', 31), ('Q', 33), ('S', 35),
    ('T', 36), ('W', 39), ('Y', 41), ('ᵊ', 42), ('a', 43), ('b', 44), ('c', 45), ('d', 46), ('e', 47), ('f', 48), ('h', 50), ('i', 51), ('j', 52),
    ('k', 53), ('l', 54), ('m', 55), ('n', 56), ('o', 57), ('p', 58), ('q', 59), ('r', 60), ('s', 61), ('t', 62), ('u', 63), ('v', 64), ('w', 65),
    ('x', 66), ('y', 67), ('z', 68), ('ɑ', 69), ('ɐ', 70), ('ɒ', 71), ('æ', 72), ('β', 75), ('ɔ', 76), ('ɕ', 77), ('ç', 78), ('ɖ', 80), ('ð', 81),
    ('ʤ', 82), ('ə', 83), ('ɚ', 85), ('ɛ', 86), ('ɜ', 87), ('ɟ', 90), ('ɡ', 92), ('ɥ', 99), ('ɨ', 101), ('ɪ', 102), ('ʝ', 103), ('ɯ', 110),
    ('ɰ', 111), ('ŋ', 112), ('ɳ', 113), ('ɲ', 114), ('ɴ', 115), ('ø', 116), ('ɸ', 118), ('θ', 119), ('œ', 120), ('ɹ', 123), ('ɾ', 125), ('ɻ', 126),
    ('ʁ', 128), ('ɽ', 129), ('ʂ', 130), ('ʃ', 131), ('ʈ', 132), ('ʧ', 133), ('ʊ', 135), ('ʋ', 136), ('ʌ', 138), ('ɣ', 139), ('ɤ', 140), ('χ', 142),
    ('ʎ', 143), ('ʒ', 147), ('ʔ', 148), ('ˈ', 156), ('ˌ', 157), ('ː', 158), ('ʰ', 162), ('ʲ', 164), ('↓', 169), ('→', 171), ('↗', 172), ('↘', 173),
    ('ᵻ', 177),
];

/// espeak-ng's IPA for American English as Kokoro writes it (the changes of the reference, longest first).
const CHANGES: &[(&str, &str)] = &[
    ("a\u{361}ɪ", "I"),
    ("a\u{361}ʊ", "W"),
    ("d\u{361}ʒ", "ʤ"),
    ("e\u{361}ɪ", "A"),
    ("t\u{361}ʃ", "ʧ"),
    ("ɔ\u{361}ɪ", "Y"),
    ("o\u{361}ʊ", "O"),
    ("ə\u{361}l", "ᵊl"),
    ("ɜːɹ", "ɜɹ"),
    ("ɜː", "ɜɹ"),
    ("ɪə", "iə"),
    ("ʔˌn\u{329}", "tn"),
    ("ʔn\u{329}", "tn"),
    ("ʔn", "tn"),
    ("ʔ", "t"),
    ("ʲo", "jo"),
    ("ʲə", "jə"),
    ("ʲ", ""),
    ("ɚ", "əɹ"),
    ("e", "A"),
    ("r", "ɹ"),
    ("x", "k"),
    ("ç", "k"),
    ("ɐ", "ə"),
    // The flap of American English ("water") is a `T` in the reference.
    ("ɾ", "T"),
    ("ɬ", "l"),
];

pub fn ipa_to_kokoro(ipa: &str) -> String {
    let mut out = ipa.to_string();
    for (from, to) in CHANGES {
        out = out.replace(from, to);
    }
    // Length marks and tie bars that are left have no sign in the table.
    out.replace(['ː', '\u{361}'], "")
}

/// The numbers of the signs the model knows, in order; a sign it does not know is left out, as the reference does.
pub fn ids(phonemes: &str) -> Vec<i64> {
    phonemes.chars().filter_map(|c| VOCAB.iter().find(|(s, _)| *s == c).map(|(_, n)| *n)).collect()
}
