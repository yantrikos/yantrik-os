//! Words to phonemes with `espeak-ng`, a program of its own (GPL-3, from Debian's package, never linked), asked one clause at a time
//! so that the stops that give a voice its rhythm stay where they were.
use std::io::Write;
use std::process::{Command, Stdio};

use crate::ids::ipa_to_kokoro;
use crate::speak::{Failed, Phonemizer};

const PROGRAM: &str = "/usr/bin/espeak-ng";

/// The text as clauses: words, and the stop that ended them (`, . ! ? ; :`). A stop inside a word (`3.5`, `U.S.`) is no stop.
pub fn clauses(text: &str) -> Vec<(String, Option<char>)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut words = String::new();
    for (i, c) in chars.iter().enumerate() {
        let ends = matches!(c, ',' | '.' | '!' | '?' | ';' | ':') && chars.get(i + 1).is_none_or(|n| n.is_whitespace());
        if ends {
            out.push((words.trim().to_string(), Some(*c)));
            words.clear();
        } else {
            words.push(*c);
        }
    }
    if !words.trim().is_empty() {
        out.push((words.trim().to_string(), None));
    }
    out
}

/// Joins the phonemes of clauses with the stops put back, a space between the clauses. A stop with no words before it says nothing.
pub fn assemble(parts: Vec<(String, Option<char>)>) -> String {
    let mut out = String::new();
    for (phonemes, stop) in parts.into_iter().filter(|(p, _)| !p.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&phonemes);
        out.extend(stop);
    }
    out
}

pub struct Espeak;

impl Espeak {
    fn ipa(words: &str) -> Result<String, Failed> {
        let mut child = Command::new(PROGRAM) // fixed-program: espeak-ng
            .args(["-q", "--ipa", "--tie", "-v", "en-us", "--stdin"])
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Failed::Phonemes)?;
        let mut stdin = child.stdin.take().ok_or(Failed::Phonemes)?;
        // On a thread of its own: a pipe that is full must not hold the worker.
        // `espeak-ng --stdin` drops the last sign of a text that has no line end: the words go with one behind them.
        let text = format!("{words}\n");
        let writer = std::thread::spawn(move || stdin.write_all(text.as_bytes()));
        let out = child.wait_with_output().map_err(|_| Failed::Phonemes)?;
        let _ = writer.join();
        if !out.status.success() {
            return Err(Failed::Phonemes);
        }
        let text = String::from_utf8(out.stdout).map_err(|_| Failed::Phonemes)?;
        Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}

impl Phonemizer for Espeak {
    fn phonemes(&self, text: &str) -> Result<String, Failed> {
        let mut parts = Vec::new();
        for (words, stop) in clauses(text) {
            let ipa = if words.chars().any(char::is_alphanumeric) { ipa_to_kokoro(&Self::ipa(&words)?) } else { String::new() };
            parts.push((ipa, stop));
        }
        Ok(assemble(parts))
    }
}
