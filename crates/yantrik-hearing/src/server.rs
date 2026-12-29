use crate::wire::{Header, MAX_SAMPLES, MAX_TEXT, READY};
use std::io::{Read, Write};
use yantrik_hearing::Error;
use zeroize::Zeroizing;

pub(super) fn serve(
    mut input: impl Read,
    mut output: impl Write,
    mut decode: impl FnMut(&[f32]) -> Result<String, Error>,
) -> Result<(), Error> {
    output
        .write_all(&READY)
        .and_then(|_| output.flush())
        .map_err(|_| Error::Stopped)?;
    for turn in 1..=u64::MAX {
        let mut header = [0; Header::SIZE];
        loop {
            match input.read(&mut header[..1]) {
                Ok(0) => return Ok(()),
                Ok(_) => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Error::Stopped),
            }
        }
        input
            .read_exact(&mut header[1..])
            .map_err(|_| Error::Invalid)?;
        let count = Header::decode(header, turn, 1..=MAX_SAMPLES)?;
        let mut samples = Zeroizing::new(Vec::with_capacity(count));
        let mut buf = Zeroizing::new([0u8; 8192]);
        while samples.len() < count {
            let n = buf.len().min((count - samples.len()) * 4);
            input
                .read_exact(&mut buf[..n])
                .map_err(|_| Error::Invalid)?;
            for bytes in buf[..n].chunks_exact(4) {
                let x = f32::from_le_bytes(bytes.try_into().unwrap());
                if !x.is_finite() {
                    return Err(Error::Invalid);
                }
                samples.push(x);
            }
        }
        let reply = Zeroizing::new(decode(&samples)?);
        if reply.len() > MAX_TEXT {
            return Err(Error::Invalid);
        }
        let reply = if reply.trim().is_empty() {
            ""
        } else {
            reply.as_str()
        };
        output
            .write_all(&Header::encode(turn, reply.len()))
            .and_then(|_| output.write_all(reply.as_bytes()))
            .and_then(|_| output.flush())
            .map_err(|_| Error::Stopped)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(turn: u64, samples: &[f32]) -> Vec<u8> {
        let mut data = Header::encode(turn, samples.len()).to_vec();
        data.extend(samples.iter().flat_map(|x| x.to_le_bytes()));
        data
    }

    #[test]
    fn stand_in_receives_exactly_one_utterance_at_a_time() {
        let mut input = frame(1, &[0.25, -0.75]);
        input.extend(frame(2, &vec![0.5; MAX_SAMPLES]));
        let mut result = Vec::new();
        let mut calls = 0;
        serve(&input[..], &mut result, |pcm| {
            calls += 1;
            if calls == 1 {
                assert_eq!(pcm, [0.25, -0.75]);
                Ok("one".into())
            } else {
                assert_eq!(pcm.len(), MAX_SAMPLES);
                assert!(pcm.iter().all(|x| *x == 0.5));
                Ok("two".into())
            }
        })
        .unwrap();
        assert_eq!(calls, 2);
        let mut expected = READY.to_vec();
        expected.extend(Header::encode(1, 3));
        expected.extend(b"one");
        expected.extend(Header::encode(2, 3));
        expected.extend(b"two");
        assert_eq!(result, expected);
    }

    #[test]
    fn malformed_frames_never_reach_the_model() {
        for bad in [
            vec![1],
            Header::encode(1, 1).to_vec(),
            Header::encode(1, MAX_SAMPLES + 1).to_vec(),
            frame(1, &[]),
            frame(1, &[f32::NAN]),
            frame(1, &[f32::NEG_INFINITY]),
            frame(2, &[0.0]),
        ] {
            let mut out = Vec::new();
            assert!(serve(&bad[..], &mut out, |_| panic!("bad input decoded")).is_err());
            assert_eq!(out, READY);
        }
    }

    #[test]
    fn interrupted_header_and_silent_turns_preserve_framing() {
        struct Interrupted<R>(bool, R);
        impl<R: Read> Read for Interrupted<R> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if !self.0 {
                    self.0 = true;
                    return Err(std::io::ErrorKind::Interrupted.into());
                }
                self.1.read(buf)
            }
        }
        let input: Vec<_> = (1..=3).flat_map(|turn| frame(turn, &[0.0])).collect();
        let mut replies = ["", " \n\t", "ok"].into_iter();
        let mut out = Vec::new();
        serve(Interrupted(false, &input[..]), &mut out, |_| {
            Ok(replies.next().unwrap().into())
        })
        .unwrap();
        let mut expected = READY.to_vec();
        expected.extend(Header::encode(1, 0));
        expected.extend(Header::encode(2, 0));
        expected.extend(Header::encode(3, 2));
        expected.extend(b"ok");
        assert_eq!(out, expected);
    }

    #[test]
    fn failed_decoder_cannot_publish_a_partial_reply() {
        for len in [None, Some(MAX_TEXT + 1)] {
            let mut out = Vec::new();
            assert!(serve(&frame(1, &[0.0])[..], &mut out, |_| len
                .map(|n| "a".repeat(n))
                .ok_or(Error::Stopped))
            .is_err());
            assert_eq!(out, READY);
        }
    }
}
