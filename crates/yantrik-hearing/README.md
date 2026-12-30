# Local speech worker · #1786, slice A

The desktop still uses Whisper. This crate contains a Linux client and the
Parakeet worker. It has no UI, microphone, scheduler, model downloader or
action dispatch.

Start `Worker::start` on a background thread alongside capture. Wait for
readiness there, check the press is still valid and call `transcribe` once
with the complete audio. The predicate must reflect cancellation and session
changes during both calls. The caller must check the ticket again at delivery.
One worker serves sequential turns. Its own thread launches the child and
stays alive so bubblewrap's `--die-with-parent` survives handoff from a
short-lived startup thread. Drop the worker on disarm, pressure or idle
expiry. **Always drop off the UI thread.** Drop waits for the child to be
reaped and joins its owner thread.

Empty or invalid audio, or a cancellation or timeout before any byte goes
out, leaves a ready worker usable. A broken pipe, a malformed response or
an interrupted exchange after sending starts retires it. No automatic retry.
Silence (including whitespace alone) returns `Ok("")` and keeps the worker.

## Boundary

The client uses the shared bubblewrap sandbox, seccomp filter and descriptor
sealing. The only added mounts are read-only, from system-managed directories.

- `/opt/yantrik/lib/hearing` holds `yantrik-hearing`, `libsherpa-onnx-c-api.so`
  and `libonnxruntime.so`.
- `/opt/yantrik/models/parakeet` holds the int8 encoder, decoder, joiner and
  tokens. Packaging must verify these inputs and keep both directories
  unwritable by ordinary users.

A private Unix socket pair connects the parent to stdin and stdout. There is
no listener. The worker sends `YH01` once ready. Each request starts with a
little-endian u64 sequence starting at 1 and a u32 count of finite 16 kHz
mono f32 samples, followed by the samples in little-endian order. The reply
uses the same sequence with a u32 byte count and UTF-8 text. A zero count
is legal only in a reply and means no speech was heard. Limits are 30 s
of speech, 16 KiB of text, 20 s to start and 15 s per exchange. The worker
disables core dumps and limits virtual address space to 2,304 MiB. Rust scratch
buffers are cleared on normal return. Nothing writes transcripts or recordings
to disk. The SDK manages its own allocations.

## Verify

Run `cargo test --locked -p yantrik-hearing` for the stand-in and pipe tests.
Without a staged SDK the executable exits without a ready signal. Tests
do not fetch artifacts or require audio hardware.

For a native x86-64 smoke test use [sherpa-onnx 2.0.4](https://github.com/k2-fsa/sherpa-onnx/releases/tag/v2.0.4).
Stage the two libraries in `$YANTRIK_SHERPA_DIR/lib` and the
[matching header](https://github.com/k2-fsa/sherpa-onnx/blob/v2.0.4/sherpa-onnx/c-api/c-api.h)
in `$YANTRIK_SHERPA_DIR/include/sherpa-onnx/c-api/`. The header SHA-256 is
`584fab7e0a2e5efc2655fcf181f5949bf2fb506fbec0994c042cdf57b3ed277b`.
See the [manifest proposal](https://github.com/yantrikos/yantrik-os/issues/1786#issuecomment-8197309836)
for the archive, converted model and attribution.

Export both directory variables. Under a private `$HEARING_FIXTURE`, stage
the verified model in `parakeet/` and the two libraries in `runtime/`.
From the repository root, with the default Cargo target directory, run

```sh
cargo build --locked -p yantrik-hearing
cp target/debug/yantrik-hearing "$HEARING_FIXTURE/runtime/"
cp crates/yantrik-ui/src/voice/open-notes.wav "$HEARING_FIXTURE/"
cargo test --locked -p yantrik-hearing -- --include-ignored
```

The ignored test starts a sealed worker on a thread that exits. It sends
two seconds of silence, the synthetic Notes clip, then two 30 s turns of
the repeated clip, clean and with seeded uniform noise at about 10 dB SNR.
It never opens Notes. Add `--nocapture` to see exchange times.

On Ubuntu WSL x86-64 with two inference threads, the original 1,536 MiB
limit left only 50 MiB free. The runtime used more space when given room.
At 2,304 MiB the clean exchange took 2.17 s and the noisy one 2.11 s.
Peak virtual size reached 2,009 MiB and peak resident size reached
1,445 MiB (Linux `VmPeak` and `VmHWM`). The limit leaves about 295 MiB
above that virtual peak. In a separate run with six full-length turns,
neither peak grew after the second long turn.
