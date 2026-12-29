//! What is never read aloud, whatever the marks of the chat say: secrets. The rule is simple, and it is the same whether the text
//! comes whole, letter by letter or split anywhere (it is judged sentence by sentence, after the cut), and both on the raw text and on
//! what the voice would say of it.
//!
//! * A secret word (`password`, `PIN`, `OTP`, `CVV`, `API key`, `seed phrase`, ...; whole words, any case, accents folded; in German
//!   also as the beginning or end of a compound: `Routerpasswort`, `Zahlenkombination`) in a sentence of the answer: that sentence and
//!   the rest of the answer are left out. In the person's question: the whole answer stays on the screen.
//! * `code` and `key` count only when a value goes with them, in the same sentence or the next: a word with a digit in it. "The
//!   source code is clean" is spoken. In the question they only arm the rule: from the first sentence that holds a value on, the rest of
//!   the answer is left out ("what is my locker code" with "It's 4821.").
//! * With none of these words: a card or an account number (13 to 19 digits, with single spaces, dashes, dots or long dashes between,
//!   also when a cut fell in the middle of it), an IBAN, and four or more digit words in a row ("four eight two one") are left out; only
//!   that sentence.
//! * Digits are the digits of every script.
//!
//! In place of what is left out, [`crate::CODE_ON_SCREEN`] is said, once.
//!
//! A named limit: the rule only looks forward. "It is 4821. That is your locker code." is spoken up to the second sentence: the value
//! is said before the word that would have named it, and what was said is not taken back. It is a heuristic and errs toward the screen
//! ("pin it to the top" leaves the rest of that answer out); digit words are listed in English, German and Spanish only.

use crate::digits::{ascii_digits, digit_words_in_a_row};

/// Whole words and phrases (accents folded, any case) that introduce a secret, in the languages that ship with the desktop: English,
/// German, Spanish, French and Portuguese for the words; digit words in English, German and Spanish only (the others are not checked).
const SECRET_SPACED: &[&str] = &[
    "password", "passwords", "passcode", "passcodes", "passphrase", "passphrases", "pass phrase", "pin", "pins", "otp", "cvv", "cvc", "one-time",
    "verification", "security code", "security codes", "combination", "combinations", "recovery phrase", "seed phrase", "secret word", "passkey",
    "passkeys", "api key", "api keys", "wifi key", "wi-fi key", "access token", "account number", "social security number",
    "kennwort", "geheimzahl", "contrasena", "contrasenas", "combinacion", "mot de passe", "mots de passe", "code secret", "senha", "senhas",
    "palavra-passe", "palavra passe",
];

/// German joins words: these count as the beginning or the end of a word too (`Routerpasswort`, `Zahlenkombination`).
const SECRET_JOINED: &[&str] = &["passwort", "kennwort", "geheimzahl", "sicherheitscode", "bestatigungscode", "kombination"];

/// The same in the scripts that run words together (found anywhere in a sentence).
const SECRET_RUN: &[&str] = &[
    "\u{92a}\u{93e}\u{938}\u{935}\u{930}\u{94d}\u{921}", "\u{92a}\u{93f}\u{928}", "\u{913}\u{91f}\u{940}\u{92a}\u{940}", // पासवर्ड पिन ओटीपी
    "\u{643}\u{644}\u{645}\u{629} \u{627}\u{644}\u{645}\u{631}\u{648}\u{631}", "\u{643}\u{644}\u{645}\u{629} \u{627}\u{644}\u{633}\u{631}", "\u{631}\u{645}\u{632} \u{627}\u{644}\u{62a}\u{62d}\u{642}\u{642}", // كلمة المرور, كلمة السر, رمز التحقق
    "\u{30d1}\u{30b9}\u{30ef}\u{30fc}\u{30c9}", "\u{66b8}\u{8a3c}\u{756a}\u{53f7}", "\u{30ef}\u{30f3}\u{30bf}\u{30a4}\u{30e0}", "\u{8a8d}\u{8a3c}\u{30b3}\u{30fc}\u{30c9}", // パスワード 暗証番号 ワンタイム 認証コード
    "\u{bc44}\u{bc00}\u{bc88}\u{d638}", "\u{d328}\u{c2a4}\u{c6cc}\u{b4dc}", "\u{c778}\u{c99d}\u{bc88}\u{d638}", // 비밀번호 패스워드 인증번호
    "\u{5bc6}\u{7801}", "\u{5bc6}\u{78bc}", "\u{53e3}\u{4ee4}", "\u{9a8c}\u{8bc1}\u{7801}", "\u{9a57}\u{8b49}\u{78bc}", "\u{5bc6}\u{94a5}", // 密码 密碼 口令 验证码 驗證碼 密钥
];

/// Words that are a secret only when a value goes with them.
const WEAK_SPACED: &[&str] = &["code", "codes", "key", "keys", "codigo", "clave", "schlussel", "cle"];
/// The same, joined in German (`Turcode`, `Zugangscode`).
const WEAK_JOINED: &[&str] = &["code", "schlussel"];
const WEAK_RUN: &[&str] = &["\u{915}\u{94b}\u{921}", "\u{643}\u{631}\u{645}\u{632}", "\u{30b3}\u{30fc}\u{30c9}", "\u{ce54}\u{b4dc}", "\u{4ee3}\u{7801}", "\u{4ee3}\u{78bc}"];

/// What was judged of the sentences so far in one answer.
#[derive(Debug, Default)]
pub struct Watch {
    /// A secret word or a code with its value was met: the rest of the answer stays on the screen.
    hidden: bool,
    /// The sentence before held `code` or `key`: a value in this one makes it a secret.
    weak_before: bool,
    /// The question named `code` or `key`: the first sentence that holds a value is a secret.
    question_weak: bool,
    /// How the sentence before ended, if it ended in digits (a cut may fall in the middle of a card).
    trail: String,
}

/// Lower case, white space collapsed, digits of every script as `0`-`9`, accents and combining signs folded away (`contraseña` written
/// with a separate sign too): the same word whichever way it was typed.
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in ascii_digits(s).chars().flat_map(char::to_lowercase) {
        match c {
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

fn weak_in(text: &str) -> bool {
    WEAK_SPACED.iter().any(|w| has_phrase(text, w)) || has_joined(text, WEAK_JOINED) || WEAK_RUN.iter().any(|w| text.contains(w))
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

/// A word with a digit in it, or four digit words in a row.
fn holds_a_value(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_digit()) || digit_words_in_a_row(text) >= 4
}

fn is_card_sep(c: char) -> bool {
    matches!(c, ' ' | '-' | '.' | '\u{2010}'..='\u{2015}' | '\u{2212}')
}

/// 13 to 19 digits, with up to three signs (space, dash, dot, long dash: " - " too) between the groups.
fn looks_like_a_card(text: &str) -> bool {
    let (mut digits, mut seps) = (0usize, 0usize);
    let ends = |n: usize| (13..=19).contains(&n);
    for c in text.chars() {
        if c.is_ascii_digit() {
            if seps > 3 {
                if ends(digits) {
                    return true;
                }
                digits = 0;
            }
            digits += 1;
            seps = 0;
        } else if is_card_sep(c) && digits > 0 {
            seps += 1;
        } else {
            if ends(digits) {
                return true;
            }
            digits = 0;
            seps = 0;
        }
    }
    ends(digits)
}

/// The end of the text if it ends in digits and their signs (a cut may fall in the middle of a card); the same for its beginning.
fn digit_end(text: &str) -> &str {
    let t = text.trim_end();
    let start = t.char_indices().rev().take_while(|(_, c)| c.is_ascii_digit() || is_card_sep(*c)).last().map_or(t.len(), |(i, _)| i);
    if t[start..].ends_with(|c: char| c.is_ascii_digit()) { &t[start..] } else { "" }
}

fn digit_start(text: &str) -> &str {
    let t = text.trim_start();
    let end = t.char_indices().find(|(_, c)| !(c.is_ascii_digit() || is_card_sep(*c))).map_or(t.len(), |(i, _)| i);
    if t.starts_with(|c: char| c.is_ascii_digit()) { &t[..end] } else { "" }
}

/// `DE89 3704 0044 0532 0130 00`, `GB29NWBK60161331926819`: two letters, two digits, and up to thirty more, in groups or not.
fn looks_like_an_iban(text: &str) -> bool {
    let tokens: Vec<String> = text.split_whitespace().map(|t| t.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_uppercase()).collect();
    for (i, first) in tokens.iter().enumerate() {
        let b = first.as_bytes();
        if b.len() < 4 || !b[..2].iter().all(u8::is_ascii_uppercase) || !b[2..4].iter().all(u8::is_ascii_digit) || !first.bytes().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        let mut joined = first.clone();
        let mut j = i + 1;
        loop {
            let digits = joined.bytes().filter(u8::is_ascii_digit).count();
            if (15..=34).contains(&joined.len()) && digits >= 8 {
                return true;
            }
            match tokens.get(j) {
                Some(next) if joined.len() < 34 && !next.is_empty() && next.len() <= 4 && next.bytes().all(|c| c.is_ascii_alphanumeric()) => joined.push_str(next),
                _ => break,
            }
            j += 1;
        }
    }
    false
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
    fn of(text: &str) -> Facts {
        let folded = fold(text);
        Facts {
            strong: strong_in(&folded),
            weak: weak_in(&folded),
            value: holds_a_value(&folded),
            pattern: looks_like_a_card(&folded) || looks_like_an_iban(&ascii_digits(text)) || digit_words_in_a_row(&folded) >= 4,
        }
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
        let facts = spoken.map_or_else(|| Facts::of(raw), |s| Facts::of(raw).or(Facts::of(s)));
        let mut pattern = facts.pattern;
        // A card cut in two (a long piece is cut at its last space): the end of the sentence before and the beginning of this one.
        let (tail, head) = (digit_end(&self.trail), digit_start(&fold(raw)).to_string());
        if !tail.is_empty() && !head.is_empty() {
            pattern |= looks_like_a_card(&format!("{tail} {head}"));
        }
        self.trail = fold(raw);
        let secret = facts.strong || (facts.weak || self.weak_before || self.question_weak) && facts.value;
        self.weak_before = facts.weak;
        self.hidden = secret;
        secret || pattern
    }
}
