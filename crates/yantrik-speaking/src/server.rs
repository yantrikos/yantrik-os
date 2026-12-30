//! The worker's side of the pipe: one sentence in, its sound out, one turn at a time.
use std::io::{ErrorKind, Read, Write};

use crate::speak::Failed;
use crate::wire::{askable, Header, CANNOT, MAX_SOUND, MAX_TEXT, READY};
use yantrik_sealed_pipe::Error;

pub fn serve(mut input: impl Read, mut output: impl Write, mut speak: impl FnMut(&str) -> Result<Vec<u8>, Failed>) -> Result<(), Error> {
    output.write_all(&READY).and_then(|_| output.flush()).map_err(|_| Error::Stopped)?;
    for turn in 1..=u64::MAX {
        let mut header = [0; Header::SIZE];
        loop {
            match input.read(&mut header[..1]) {
                Ok(0) => return Ok(()),
                Ok(_) => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Err(Error::Stopped),
            }
        }
        input.read_exact(&mut header[1..]).map_err(|_| Error::Invalid)?;
        let count = Header::decode(header, turn, 1..=MAX_TEXT)?;
        let mut text = vec![0; count];
        input.read_exact(&mut text).map_err(|_| Error::Invalid)?;
        let text = std::str::from_utf8(&text).ok().filter(|t| askable(t)).ok_or(Error::Invalid)?;
        // A sentence that cannot be made is an answer, and costs that sentence only.
        let Ok(sound) = speak(text) else {
            output
                .write_all(&Header::encode(turn, CANNOT.len()))
                .and_then(|_| output.write_all(&CANNOT))
                .and_then(|_| output.flush())
                .map_err(|_| Error::Stopped)?;
            continue;
        };
        if sound.len() > MAX_SOUND || sound.len() % 2 != 0 {
            return Err(Error::Invalid);
        }
        output
            .write_all(&Header::encode(turn, sound.len()))
            .and_then(|_| output.write_all(&sound))
            .and_then(|_| output.flush())
            .map_err(|_| Error::Stopped)?;
    }
    Ok(())
}
