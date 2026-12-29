//! What is never read aloud, whatever the marks of the chat say: secrets. The rule is the same whether the text comes whole, letter by
//! letter or split anywhere (it is judged sentence by sentence, after the cut), on the text as written and on what the voice would say.
//!
//! From the first sentence that holds one of these, the rest of the answer stays on the screen ([`crate::CODE_ON_SCREEN`], once):
//!
//! * a secret word (`password`, `PIN`, `OTP`, `CVV`, `API key`, `seed phrase`, ...; whole words, any case, accents folded; in German
//!   also as the beginning or end of a compound: `Routerpasswort`). In the person's question: the whole answer stays on the screen;
//! * `code`, `key`, `combination` and `verification` with a value, in the same sentence or the next: three digits or more, a word of
//!   letters and digits, or two number words ("nine fifteen"). "The codebase has 12 crates" is spoken. `code` as the end of a word
//!   only in German (`Türcode`). In the question they only arm the rule ("what is my locker code" with "It's 4821.");
//! * a run of twelve digits or more, or the shape 3-2-4 ([`crate::digits`]), and four number words in a row.
//!
//! Signs of no width and soft hyphens are taken out before anything is judged. A named limit: the rule only looks forward. "It is 4821.
//! That is your locker code." is spoken up to the second sentence. It errs toward the screen ("pin it to the top"); number words are
//! listed in English, German and Spanish only.

use crate::digits::{ascii_digits, has_a_long_run, without_dates_and_amounts, words_in_a_row};
use crate::speech::english;

/// Whole words and phrases (accents folded, any case) that introduce a secret, in the languages that ship with the desktop: English,
/// German, Spanish, French and Portuguese for the words; digit words in English, German and Spanish only (the others are not checked).
const SECRET_SPACED: &[&str] = &[
    "password", "passwords", "passcode", "passcodes", "passphrase", "passphrases", "pass phrase", "pwd", "passwd", "pin", "pins", "otp", "cvv", "cvc",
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
const WEAK_SPACED: &[&str] = &["code", "codes", "key", "keys", "combination", "combinations", "combinacion", "verification", "codigo", "clave", "schlussel", "cle"];
/// The same, joined in German (`Turcode`, `Zugangscode`, `Zahlenkombination`): as the end of a word `code`, and only where the text is not English.
const WEAK_JOINED: &[&str] = &["code", "schlussel", "kombination"];
const WEAK_RUN: &[&str] = &["\u{915}\u{94b}\u{921}", "\u{643}\u{631}\u{645}\u{632}", "\u{30b3}\u{30fc}\u{30c9}", "\u{ce54}\u{b4dc}", "\u{4ee3}\u{7801}", "\u{4ee3}\u{78bc}"];

/// What was judged of the sentences so far in one answer.
#[derive(Debug, Default)]
pub struct Watch {
    /// A secret was met: the rest of the answer stays on the screen.
    hidden: bool,
    /// The sentence before held `code` or `key`: a value in this one makes it a secret.
    weak_before: bool,
    /// The question named `code` or `key`: the first sentence that holds a value is a secret.
    question_weak: bool,
}

/// Lower case, white space collapsed, digits of every script as `0`-`9`, accents and combining signs folded away (`contraseña` written
/// with a separate sign too): the same word whichever way it was typed.
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in ascii_digits(s).chars().flat_map(char::to_lowercase) {
        match c {
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => {}
            '\u{300}'..='\u{36f}' => {}
            '\u{e0}'..='\u{e5}' => out.push('a'),
            '\u{e7}' => out.push('c'),
            '\u{e8}'..='\u{eb}' => out.push('e'),
            '\u{ec}'..='\u{ef}' => out.push('i'),
            '\u{f1}' => out.push('n'),
            '\u{f2}'..='\u{f6}' => out.push('o'),
            '\u{f9}'..='\u{fc}' => out.push('u'),
            '\u{fd}' | '\u{ff}' => out.push('y'),
            '\u{df}' => out.push_str("ss"),
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Whether `phrase` stands in `text` as whole words.
fn has_phrase(text: &str, phrase: &str) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find(phrase) {
        let start = from + at;
        let end = start + phrase.len();
        let before = text[..start].chars().next_back().is_none_or(|c| !is_word_char(c));
        let after = text[end..].chars().next().is_none_or(|c| !is_word_char(c));
        if before && after {
            return true;
        }
        from = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Whether a word of the text begins or ends with one of the parts.
fn has_joined(text: &str, parts: &[&str]) -> bool {
    text.split(|c: char| !is_word_char(c)).any(|w| parts.iter().any(|p| w.starts_with(p) || w.ends_with(p)))
}

fn strong_in(text: &str) -> bool {
    SECRET_SPACED.iter().any(|w| has_phrase(text, w)) || has_joined(text, SECRET_JOINED) || SECRET_RUN.iter().any(|w| text.contains(w))
}

/// `code` and its kin; a German compound only in a text that is not English (`Türcode`, but not `codebase`, `coder` or `barcode`).
fn weak_in(text: &str) -> bool {
    WEAK_SPACED.iter().any(|w| has_phrase(text, w)) || WEAK_RUN.iter().any(|w| text.contains(w)) || (!english(text) && has_joined(text, WEAK_JOINED))
}

/// What a question asks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Nothing,
    /// `code` or `key`: the answer is left out from the first sentence that holds a value.
    Code,
    /// A secret word: the whole answer stays on the screen.
    Secret,
}

pub fn question_asks_for(question: &str) -> Asked {
    let text = fold(question);
    if strong_in(&text) {
        Asked::Secret
    } else if weak_in(&text) {
        Asked::Code
    } else {
        Asked::Nothing
    }
}

/// Three digits or more (dates, times and amounts do not count), a word of letters and digits, or two number words ("nine fifteen").
fn holds_a_value(text: &str, words: bool) -> bool {
    let plain = without_dates_and_amounts(text);
    let mixed = plain.split_whitespace().any(|w| w.chars().count() >= 3 && w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(char::is_alphabetic));
    plain.chars().filter(char::is_ascii_digit).count() >= 3 || mixed || (words && words_in_a_row(&plain) >= 2)
}

/// What one text (the raw sentence, or what the voice would say of it) holds.
#[derive(Default)]
struct Facts {
    strong: bool,
    weak: bool,
    value: bool,
    pattern: bool,
}

impl Facts {
    /// `said`: what the voice would say of a sentence (its times are words by then, and are no value).
    fn of(text: &str, said: bool) -> Facts {
        let folded = fold(text);
        Facts { strong: strong_in(&folded), weak: weak_in(&folded), value: holds_a_value(&folded, !said), pattern: has_a_long_run(&folded) || words_in_a_row(&folded) >= 4 }
    }

    fn or(self, other: Facts) -> Facts {
        Facts { strong: self.strong | other.strong, weak: self.weak | other.weak, value: self.value | other.value, pattern: self.pattern | other.pattern }
    }
}

impl Watch {
    /// The person's question, asked before the answer: what it names arms the rule.
    pub fn question(&mut self, asked: Asked) {
        self.question_weak |= asked == Asked::Code;
    }

    /// A new start of the same answer (a mind took back what it streamed): what was met is forgotten, what was asked is not.
    pub fn restart(&mut self) {
        *self = Watch { question_weak: self.question_weak, ..Watch::default() };
    }

    /// Whether this sentence of the answer is left out. Asked once for every sentence, in order, with the sentence as written and what
    /// the voice would say of it (`None`: nothing).
    pub fn leaves_out(&mut self, raw: &str, spoken: Option<&str>) -> bool {
        if self.hidden {
            return true;
        }
        let facts = spoken.map_or_else(|| Facts::of(raw, false), |s| Facts::of(raw, false).or(Facts::of(s, true)));
        self.hidden = facts.strong || facts.pattern || (facts.weak || self.weak_before || self.question_weak) && facts.value;
        self.weak_before = facts.weak;
        self.hidden
    }
}
