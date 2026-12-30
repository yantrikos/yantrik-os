use super::ids::*;
use std::collections::HashSet;

fn id(c: char) -> i64 {
    VOCAB.iter().find(|(s, _)| *s == c).unwrap_or_else(|| panic!("{c:?} is not in the table")).1
}

#[test]
fn the_table_has_no_sign_or_number_twice_and_stays_inside_the_models_range() {
    let signs: HashSet<_> = VOCAB.iter().map(|(c, _)| *c).collect();
    let numbers: HashSet<_> = VOCAB.iter().map(|(_, n)| *n).collect();
    assert_eq!(signs.len(), VOCAB.len(), "a sign twice");
    assert_eq!(numbers.len(), VOCAB.len(), "a number twice");
    assert!(VOCAB.len() >= 100, "{}", VOCAB.len());
    assert!(VOCAB.iter().all(|(_, n)| (1..178).contains(n)), "the model has 178 rows, number 0 is the padding");
}

/// Numbers that the model's `config.json` gives, as far as they could be recalled (not fetched: see `the_table_matches_the_models_config`).
#[test]
fn signs_have_the_numbers_the_model_was_trained_with() {
    for (c, n) in [
        (' ', 16), ('.', 4), (',', 3), ('?', 6), ('!', 5), ('A', 24), ('I', 25), ('O', 31), ('W', 39), ('Y', 41), ('a', 43), ('b', 44), ('d', 46),
        ('f', 48), ('h', 50), ('i', 51), ('j', 52), ('k', 53), ('l', 54), ('m', 55), ('n', 56), ('o', 57), ('p', 58), ('s', 61), ('t', 62), ('u', 63),
        ('v', 64), ('w', 65), ('z', 68), ('ɑ', 69), ('ɐ', 70), ('æ', 72), ('ð', 81), ('ʤ', 82), ('ə', 83), ('ɛ', 86), ('ɜ', 87), ('ɡ', 92),
        ('ɪ', 102), ('ŋ', 112), ('ɔ', 76), ('ɹ', 123), ('ʃ', 131), ('ʧ', 133), ('ʊ', 135), ('ʌ', 138), ('ʒ', 147), ('θ', 119), ('ˈ', 156), ('ˌ', 157),
        ('ː', 158), ('ᵊ', 42),
    ] {
        assert_eq!(id(c), n, "{c:?}");
    }
}

#[test]
fn what_espeak_says_for_common_english_ends_as_signs_the_model_knows() {
    // Typical `espeak-ng --ipa -v en-us` lines.
    for ipa in [
        "həlˈoʊ ðɛɹ",
        "ɪt͡ʃ ˈɑːɹ d͡ʒˈɔɪ tʃˈɛɹ",
        "ˈa͡ɪ wˈɪl ɡˈoʊ hˈoʊm",
        "ðə kwˈɪk bɹˈaʊn fˈɑːks ʒˈuː θɹˈuː",
        "ɚ ˈɜːɹ bˈɜːd ɡɹˈeɪt",
        "wˈʌn tˈuː θɹˈiː",
        "ˈɛnɪ ʔˈɛs ˈoʊ",
        "ˈɑːɹ ɡˈɛt ɹˈiːəl",
    ] {
        let k = ipa_to_kokoro(ipa);
        let unknown: Vec<char> = k.chars().filter(|c| !VOCAB.iter().any(|(s, _)| s == c)).collect();
        assert!(unknown.is_empty(), "{ipa} -> {k}: {unknown:?}");
    }
}

#[test]
fn diphthongs_affricates_and_length_marks_change_as_kokoro_writes_them() {
    assert_eq!(ipa_to_kokoro("a\u{361}ɪ"), "I");
    assert_eq!(ipa_to_kokoro("a\u{361}ʊ"), "W");
    assert_eq!(ipa_to_kokoro("e\u{361}ɪ"), "A");
    assert_eq!(ipa_to_kokoro("o\u{361}ʊ"), "O");
    assert_eq!(ipa_to_kokoro("ɔ\u{361}ɪ"), "Y");
    assert_eq!(ipa_to_kokoro("d\u{361}ʒ"), "ʤ");
    assert_eq!(ipa_to_kokoro("t\u{361}ʃ"), "ʧ");
    assert_eq!(ipa_to_kokoro("ɚ"), "əɹ");
    assert_eq!(ipa_to_kokoro("r"), "ɹ");
    assert_eq!(ipa_to_kokoro("ɜːɹ"), "ɜɹ");
    assert_eq!(ipa_to_kokoro("ɜː"), "ɜɹ");
    assert_eq!(ipa_to_kokoro("ʔ"), "t");
    assert_eq!(ipa_to_kokoro("ɐ"), "ə");
    assert_eq!(ipa_to_kokoro("ɬ"), "l");
    assert_eq!(ipa_to_kokoro("ʲ"), "");
}

#[test]
fn signs_become_numbers_in_order_and_unknown_ones_are_left_out() {
    assert_eq!(ids("a b"), [43, 16, 44]);
    assert_eq!(ids("a\u{1F600}b"), [43, 44]);
    assert!(ids("").is_empty());
}

/// The vocabulary of a `config.json` of Kokoro: sign and number, read as JSON (a comma and a quote are signs too).
fn vocab_of(text: &str) -> Vec<(char, i64)> {
    let config: serde_json::Value = serde_json::from_str(text).unwrap();
    config["vocab"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(sign, n)| {
            let mut chars = sign.chars();
            let (c, rest) = (chars.next().unwrap(), chars.next());
            assert!(rest.is_none(), "one sign: {sign}");
            (c, n.as_i64().unwrap())
        })
        .collect()
}

#[test]
fn the_vocabulary_of_a_config_is_read_as_json_with_the_comma_and_the_quote_as_signs() {
    let config = "{\n  \"n_token\": 178,\n  \"vocab\": {\n    \";\": 1,\n    \",\": 3,\n    \"\\\"\": 11,\n    \"\\u0303\": 17,\n    \"\\\\\": 99,\n    \"a\": 43\n  }\n}";
    let mut got = vocab_of(config);
    got.sort();
    assert_eq!(got, [('"', 11), (',', 3), (';', 1), ('\\', 99), ('a', 43), ('\u{303}', 17)]);
}

/// Needs `KOKORO_CONFIG`: the `config.json` of `hexgrad/Kokoro-82M` (or of its ONNX build). Not run in CI.
#[test]
#[ignore = "needs config.json of hexgrad/Kokoro-82M in KOKORO_CONFIG"]
fn the_table_matches_the_models_config() {
    let text = std::fs::read_to_string(std::env::var("KOKORO_CONFIG").unwrap()).unwrap();
    let mut found = vocab_of(&text);
    assert!(found.len() > 100, "{}", found.len());
    let mut ours: Vec<_> = VOCAB.to_vec();
    ours.sort();
    found.sort();
    assert_eq!(ours, found);
}

#[test]
fn a_flap_is_a_t_for_american_english_as_the_reference_has_it() {
    assert_eq!(ipa_to_kokoro("wˈɔːɾɚ"), "wˈɔTəɹ");
    assert!(ids("T").len() == 1, "T is a sign of the table");
}
