//! One sentence into sound: phonemes, pieces that fit the model, the model, silence off, pauses between.
use crate::ids::{ids, ipa_to_kokoro};
use crate::pcm::{join, to_pcm16, trim};
use crate::pieces::{split, Cut, Measure, MAX_TOKENS};
use crate::style::{Style, DIM};
use crate::wire::MAX_SOUND;

/// A step failed. It says which, never what was being said.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Failed {
    Phonemes,
    Model,
    /// A word that the model cannot take whole.
    TooLong,
    /// More sound than may be sent.
    TooMuch,
}

pub trait Phonemizer {
    /// Kokoro's phonemes for a text.
    fn phonemes(&self, text: &str) -> Result<String, Failed>;
}

pub trait Model {
    /// Samples at 24 kHz for the signs (with the padding at both ends) in a style.
    fn run(&mut self, ids: &[i64], style: &[f32; DIM]) -> Result<Vec<f32>, Failed>;
}

/// 16-bit mono at 24 kHz; empty when there was nothing to say (a text with no word in it).
pub fn speak(text: &str, phonemizer: &dyn Phonemizer, style: &Style, model: &mut dyn Model) -> Result<Vec<u8>, Failed> {
    let pieces = split(text, &mut |piece: &str| {
        let signs = ids(&ipa_to_kokoro(&phonemizer.phonemes(piece)?));
        Ok(if signs.len() > MAX_TOKENS { Measure::TooLong } else { Measure::Fits(signs) })
    })
    .map_err(|cut| match cut {
        Cut::Unbreakable => Failed::TooLong,
        Cut::Failed(why) => why,
    })?;
    let mut sounds = Vec::new();
    for (_, signs) in pieces.into_iter().filter(|(_, signs)| !signs.is_empty()) {
        let mut padded = Vec::with_capacity(signs.len() + 2);
        padded.push(0);
        padded.extend(&signs);
        padded.push(0);
        let made = model.run(&padded, style.for_length(signs.len()))?;
        let heard = trim(&made);
        if !heard.is_empty() {
            sounds.push(heard.to_vec());
        }
    }
    let pcm = to_pcm16(&join(sounds));
    if pcm.len() > MAX_SOUND {
        return Err(Failed::TooMuch);
    }
    Ok(pcm)
}
