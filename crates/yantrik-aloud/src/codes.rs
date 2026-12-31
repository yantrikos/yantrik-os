//! What is never read aloud, whatever the marks of the chat say: secrets. One pure judge, [`hidden`], asked over the answer as it was
//! written (the text of the lines the cutter was given, nothing glued or rewritten) before anything of it is spoken; the same text gives
//! the same answer however it was cut or arrived. Yes means nothing that waits is said, nor anything after it ([`crate::CODE_ON_SCREEN`], once).
//!
//! It says yes to:
//!
//! * a secret word (`password`, `PIN`, `OTP`, `CVV`, `API key`, `seed phrase`, ...; whole words, any case, accents folded; in German
//!   also as the beginning or end of a compound: `Routerpasswort`), in the question or in the text;
//! * twelve digits or more in a run, or the shape 3-2-4 in one ([`crate::digits`]), and four number words in a row;
//! * a weak word (`code`, `key`, `combination`, `verification`, and any word that ends in `code`) with a value: in the question, a value
//!   anywhere in the answer; in the text, a value within 100 characters after it or 40 before it. Nothing is taken out before this count
//!   but a few harmless phrases (`error code`, `dress code`, `key points`).
//!
//! * a word of letters and digits that is no unit, version, time, ordinal or name of a thing in daily use ([`crate::mixed`]), anywhere;
//! * `secret`, `login`, `username` (and the words of the other languages) with a value, as the weak words; and three digits or more, the single
//!   ones in a row too, within 40 characters before or 100 after `door`, `gate`, `alarm`, `safe`, `locker`, `router`, `wifi`, `garage` (a time or
//!   a date is no code).
//!
//! Named limits: it errs toward the screen ("pin it to the top", "Unicode 15 has 149,813 characters"). It can miss a value said well before
//! its word ("It is 4821. That is your locker code." is spoken up to the second sentence), a password after an everyday word ("pass is
//! bluehorse"), a code of two digits, and a bank account number with letters in it. Number words are listed in English, German and Spanish
//! only; dates and times that are real are not counted as runs. Two more: a code more than 100 characters after its word is not seen
//! (the text between them is not a value), and a run of years from 1900 to 2099 is no card ("In 2023, 2024, 2025 it grew.").

use unicode_normalization::UnicodeNormalization;

use crate::digits::{ascii_digits, has_a_long_run, has_three_digits, holds_a_value, words_in_a_row};
use crate::mixed::has_secret_shaped_word;

/// Whole words and phrases (accents folded, any case) that introduce a secret, in the languages that ship with the desktop: English,
/// German, Spanish, French and Portuguese for the words; digit words in English, German and Spanish only (the others are not checked).
const SECRET_SPACED: &[&str] = &[
    "password", "passwords", "passcode", "passcodes", "passphrase", "passphrases", "pass phrase", "pass word", "pwd", "passwd", "pin", "pins", "otp", "cvv", "cvc",
    "ssn", "one-time", "security code", "security codes", "recovery phrase", "seed phrase", "secret word", "passkey", "passkeys", "api key", "api keys",
    "wifi key", "wi-fi key", "access token", "account number", "social security number",
    "kennwort", "geheimzahl", "contrasena", "contrasenas", "mot de passe", "mots de passe", "code secret", "senha", "senhas",
    "palavra-passe", "palavra passe",
];

/// German joins words: these count as the beginning or the end of a word too (`Routerpasswort`, `Zahlenkombination`).
const SECRET_JOINED: &[&str] = &["passwort", "kennwort", "geheimzahl", "sicherheitscode", "bestatigungscode"];

/// The same in the scripts that run words together (found anywhere in a sentence).
const SECRET_RUN: &[&str] = &[
    "\u{92a}\u{93e}\u{938}\u{935}\u{930}\u{94d}\u{921}", "\u{92a}\u{93f}\u{928}", "\u{913}\u{91f}\u{940}\u{92a}\u{940}", // पासवर्ड पिन ओटीपी
    "\u{643}\u{644}\u{645}\u{629} \u{627}\u{644}\u{645}\u{631}\u{648}\u{631}", "\u{643}\u{644}\u{645}\u{629} \u{627}\u{644}\u{633}\u{631}", "\u{631}\u{645}\u{632} \u{627}\u{644}\u{62a}\u{62d}\u{642}\u{642}", // كلمة المرور, كلمة السر, رمز التحقق
    "\u{30d1}\u{30b9}\u{30ef}\u{30fc}\u{30c9}", "\u{66b8}\u{8a3c}\u{756a}\u{53f7}", "\u{30ef}\u{30f3}\u{30bf}\u{30a4}\u{30e0}", "\u{8a8d}\u{8a3c}\u{30b3}\u{30fc}\u{30c9}", // パスワード 暗証番号 ワンタイム 認証コード
    "\u{bc44}\u{bc00}\u{bc88}\u{d638}", "\u{d328}\u{c2a4}\u{c6cc}\u{b4dc}", "\u{c778}\u{c99d}\u{bc88}\u{d638}", // 비밀번호 패스워드 인증번호
    "\u{5bc6}\u{7801}", "\u{5bc6}\u{78bc}", "\u{53e3}\u{4ee4}", "\u{9a8c}\u{8bc1}\u{7801}", "\u{9a57}\u{8b49}\u{78bc}", "\u{5bc6}\u{94a5}", // 密码 密碼 口令 验证码 驗證碼 密钥
];

/// Words that are a secret only when a value goes with them.
const WEAK_SPACED: &[&str] = &["code", "codes", "key", "keys", "combination", "combinations", "combinacion", "verification", "codigo", "clave", "schlussel", "cle", "kombination",
    // The words of a login (a value beside them is a secret): in the other languages of the lists too.
    "secret", "secrets", "login", "logins", "username", "usernames", "geheim", "geheimnis", "benutzername", "nutzername", "anmeldename", "secreto", "secretos",
    "usuario", "usuarios", "utilisateur", "identifiant", "segredo", "segredos", "utilizador"];
/// Places a number opens or joins (`door`, `gate`, `alarm`, `safe`, `locker`, `router`, `wifi`, `garage`): three digits or more beside one is a code,
/// the single ones in a row too. A time or a date is no code.
const PLACE_WORDS: &[&str] = &[
    "door", "doors", "gate", "gates", "alarm", "alarms", "safe", "locker", "lockers", "router", "routers", "wifi", "wlan", "garage", "garages",
    "tur", "haustur", "wohnungstur", "kellertur", "eingangstur", "tor", "garagentor", "garagentur", "hoftor", "alarmanlage", "tresor", "spind", "garagenzugang",
    "puerta", "porton", "alarma", "caja", "taquilla", "garaje", "porte", "portail", "alarme", "coffre", "casier", "portao", "garagem", "cofre", "porta", "armario",
];
/// The same as the end of a word, in every language (`keycode`, `Turcode`, `Zugangscode`, `Zahlenkombination`). `keyboard` is a word of its own.
const WEAK_ENDS: &[&str] = &["code", "codes", "schlussel", "kombination"];
const WEAK_RUN: &[&str] = &["\u{915}\u{94b}\u{921}", "\u{643}\u{631}\u{645}\u{632}", "\u{30b3}\u{30fc}\u{30c9}", "\u{ce54}\u{b4dc}", "\u{4ee3}\u{7801}", "\u{4ee3}\u{78bc}"];


/// Phrases that look like a weak word and are not a secret: taken out whole before the weak words are looked for.
const HARMLESS_CODES: &[&str] = &["error", "area", "country", "postal", "zip", "dress", "source", "status", "exit", "bar", "qr"];
const HARMLESS_KEYS: &[&str] = &["point", "points", "date", "dates", "thing", "things", "idea", "ideas", "figure", "figures", "person", "people"];

/// Compatibility forms made plain first (NFKC: `H\u{2084}\u{2088}`, `\u{2460}\u{2461}`, full width letters), lower case, white space collapsed, digits of every script as `0`-`9`, accents and combining signs folded away, signs of no width and
/// `*`, backticks and `~` taken out ("pass**word**", "**4111** 1111"), and the dots between single letters ("P.I.N."): the text as it is heard.
fn fold(s: &str) -> String {
    let mut out: Vec<char> = Vec::with_capacity(s.len());
    for c in ascii_digits(&s.nfkc().collect::<String>()).chars().flat_map(char::to_lowercase) {
        match c {
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => {}
            '\u{300}'..='\u{36f}' | '*' | '`' | '~' => {}
            '\u{e0}'..='\u{e5}' => out.push('a'),
            '\u{e7}' => out.push('c'),
            '\u{e8}'..='\u{eb}' => out.push('e'),
            '\u{ec}'..='\u{ef}' => out.push('i'),
            '\u{f1}' => out.push('n'),
            '\u{f2}'..='\u{f6}' => out.push('o'),
            '\u{f9}'..='\u{fc}' => out.push('u'),
            '\u{fd}' | '\u{ff}' => out.push('y'),
            '\u{df}' => out.extend(['s', 's']),
            c => out.push(c),
        }
    }
    let single = |i: usize| out[i].is_alphabetic() && (i == 0 || !out[i - 1].is_alphabetic());
    let spelled: String = (0..out.len())
        .filter(|&i| !(out[i] == '.' && i > 0 && single(i - 1) && out.get(i + 1).is_some_and(|c| c.is_alphabetic())))
        .map(|i| out[i])
        .collect();
    spelled.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Where `phrase` stands in `text` as whole words (byte indices).
fn phrase_at(text: &str, phrase: &str) -> Vec<usize> {
    let (mut from, mut found) = (0, Vec::new());
    while let Some(at) = text[from..].find(phrase) {
        let start = from + at;
        let end = start + phrase.len();
        let before = text[..start].chars().next_back().is_none_or(|c| !is_word_char(c));
        let after = text[end..].chars().next().is_none_or(|c| !is_word_char(c));
        if before && after {
            found.push(start);
        }
        from = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    found
}

fn has_phrase(text: &str, phrase: &str) -> bool {
    !phrase_at(text, phrase).is_empty()
}

/// Whether a word of the text begins or ends with one of the parts.
fn has_joined(text: &str, parts: &[&str]) -> bool {
    text.split(|c: char| !is_word_char(c)).any(|w| parts.iter().any(|p| w.starts_with(p) || w.ends_with(p)))
}

fn strong_in(text: &str) -> bool {
    SECRET_SPACED.iter().any(|w| has_phrase(text, w)) || has_joined(text, SECRET_JOINED) || SECRET_RUN.iter().any(|w| text.contains(w))
}

/// The text with the harmless phrases taken out (each is a space).
fn without_harmless(text: &str) -> String {
    let phrases = HARMLESS_CODES.iter().flat_map(|w| [format!("{w} code"), format!("{w} codes")]).chain(HARMLESS_KEYS.iter().map(|w| format!("key {w}")));
    let mut text = text.to_string();
    for phrase in phrases {
        for at in phrase_at(&text.clone(), &phrase).into_iter().rev() {
            text.replace_range(at..at + phrase.len(), &" ".repeat(phrase.len()));
        }
    }
    text
}

/// Where the weak words of a text are, as the characters before and after which a value counts: 40 before, 100 after.
fn near_a_weak_word(text: &str, value: impl Fn(&str) -> bool) -> bool {
    near(&without_harmless(text), value, |w| WEAK_SPACED.contains(&w) || WEAK_ENDS.iter().any(|e| w.ends_with(e)), WEAK_RUN, 40)
}

/// Look on either side of a place. A flight number before a gate is an itinerary, not an entry code.
fn near_a_place(text: &str) -> bool {
    let text = text.replace("wi-fi", "wifi");
    if near(&text, has_three_digits, |w| PLACE_WORDS.contains(&w), &[], 0) {
        return true;
    }
    let mut words: Vec<_> = text.split_whitespace().collect();
    for i in 1..words.len() {
        if words[i - 1] == "flight" && words[i].trim_end_matches([',', '.']).chars().all(|c| c.is_ascii_digit()) {
            words[i] = "";
        }
    }
    near(&words.join(" "), has_three_digits, |w| PLACE_WORDS.contains(&w), &[], 40)
}

/// A labelled value can be entirely alphabetic. "The login page" has no such separator.
fn labelled_login(text: &str) -> bool {
    ["login", "username", "user name", "log-in"].iter().any(|label| {
        phrase_at(text, label).into_iter().any(|at| {
            let rest = text[at + label.len()..].trim_start();
            rest.strip_prefix([':', '=']).or_else(|| rest.strip_prefix("is ")).is_some_and(|s| s.chars().any(char::is_alphanumeric))
        })
    })
}

fn near(text: &str, value: impl Fn(&str) -> bool, is_weak: impl Fn(&str) -> bool, run_words: &[&str], before: usize) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut words = Vec::new();
    let mut start = None;
    for (i, c) in chars.iter().copied().chain(std::iter::once(' ')).enumerate() {
        match (is_word_char(c), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                let word: String = chars[s..i].iter().collect();
                if is_weak(&word) {
                    words.push((s, i));
                }
                start = None;
            }
            _ => {}
        }
    }
    for run in run_words {
        let width = run.chars().count();
        words.extend(text.match_indices(run).map(|(b, _)| text[..b].chars().count()).map(|s| (s, s + width)));
    }
    words.iter().any(|&(s, e)| value(&chars[s.saturating_sub(before)..(e + 100).min(chars.len())].iter().collect::<String>()))
}

fn has_weak(text: &str) -> bool {
    near_a_weak_word(text, |_| true)
}

/// Whether this answer, as it was written, stays on the screen. `question` is the person's, `text` is the kept text of the answer (every
/// line the cutter was given, line ends as `\n`), or the part of it that is whole words. No memory: the same two texts, the same answer.
///
/// The kept text is asked about as it is, and as the voice would have it (tags, links, code, marks and emoji out, made by the voice's own
/// functions in [`crate::speakable::heard`]): what the voice joins can never be a thing the judge did not see. `spoken` is the kept text
/// without the lines that are skipped: a run of digits that goes on after such a line is heard as one.
pub fn hidden(question: &str, text: &str, spoken: &str) -> bool {
    let question = fold(question);
    asked(&question, &fold(text)) || [text, spoken].iter().any(|t| asked(&question, &fold(&crate::speakable::heard(t))))
}

fn asked(question: &str, text: &str) -> bool {
    strong_in(question)
        || strong_in(text)
        || has_a_long_run(text)
        || words_in_a_row(text) >= 4
        || (has_weak(question) && holds_a_value(text))
        || near_a_weak_word(text, holds_a_value)
        || labelled_login(text)
        || near_a_place(text)
        || has_secret_shaped_word(text)
}
