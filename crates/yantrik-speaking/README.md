# Natural voice worker · #2111, step 1b

A sealed Linux program and its client. It is given one sentence through its
inherited pipe and answers with sound (16-bit mono, 24,000 Hz): Kokoro 82M,
voice `af_heart`. `yantrik-aloud` decides what is said before the voice sees
it; nothing here changes that. Nothing spoken is logged, put in an error or
kept: the program has no filenames from the pipe, no arguments and nothing on
stderr.

The pipe, the child's own thread, the numbered turns and the one absolute
deadline are `yantrik-sealed-pipe`, shared with `yantrik-hearing`.

## Boundary

The shared bubblewrap sandbox, seccomp filter and descriptor sealing
(`yantrik-sandbox`): no network, no home, no tools of the person's. Two
read-only mounts are added:

- `/opt/yantrik/lib/hearing` as `/hearing`: `libonnxruntime.so`, which the
  hearing worker brings.
- `/opt/yantrik/models/kokoro` as `/model`: `model_uint8.onnx` and
  `voices/af_heart.bin` (`onnx-community/Kokoro-82M-v1.0-ONNX`).

The program itself is `/usr/lib/yantrik/yantrik-speaking`, in the system that
every sealed thing reads. It starts `/usr/bin/espeak-ng` (Debian's package,
GPL-3, a program of its own and never linked) once per clause, text on its
stdin; the sandbox's seccomp filter allows that and no more than it allows
any build.

Limits: a sentence is 1 to 1,000 bytes of UTF-8 without control characters;
the sound is at most 40 s; 20 s to start; per sentence 5 s and twice the
sound that is expected (14 characters to the second); address space 1.5 GiB
(a first figure); core dumps off.

## Wire

`YS01` once the model is loaded. Each request: u64 turn (from 1), u32 byte
count, UTF-8. Each reply: the same turn, u32 byte count, 16-bit samples
(0 bytes: nothing to say). A failed or cancelled turn after the first byte
retires the child; one that was refused before it leaves the child usable.

## From words to sounds

`espeak-ng --ipa --tie -v en-us` per clause, with the stops (`, . ! ? ; :`) put
back; `ids.rs` changes the IPA to Kokoro's signs and holds the table;
`pieces.rs` cuts a sentence of more than 510 signs at a comma, else a space
(never inside a word; a word that is too long alone is refused), `pcm.rs`
joins the pieces with 0.15 s and takes silence off the ends of each piece
(at most 80 ms stays at the start, 150 ms at the end).

## Verify

`cargo test -p yantrik-speaking` runs the stand-in tests. The one that needs
the real model is `#[ignore]`d (`SPEAKING_FIXTURE`, `SPEAKING_PROGRAM`), and so
is the check of the table against the model's `config.json`
(`KOKORO_CONFIG`).

## ONNX Runtime

`ort` 2.0.0-rc.12 with `load-dynamic`, so a build needs no library. With the
feature `api-18` it asks the library for API 18 (ONNX Runtime 1.18 or newer);
its own defaults ask for 24, which a 1.23 library would refuse.

A sentence that cannot be made is an answer: the reply is one byte (`0`), the
client says `Error::Cannot`, and the worker goes on with the next sentence (a
sound is whole samples, so it is never one byte). The first sentence of a
turn and its rest have the shorter limit (3 s and once the expected length); the others 5 s and twice.
