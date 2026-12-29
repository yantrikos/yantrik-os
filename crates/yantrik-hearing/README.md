# Local speech worker · #1786, slice A

The desktop still uses Whisper. This crate contains a Linux client and the
Parakeet worker. It has no UI, microphone, scheduler, model downloader or
action dispatch.

Start `Worker::start` on a background thread alongside capture. Wait for
readiness there, check the press is still valid and call `transcribe` once
with the complete audio. The predicate must reflect cancellation and session
changes during both calls. The caller must check the ticket again at delivery.
One worker serves sequential turns. Drop it on disarm, pressure or idle expiry.
An error retires the process. There is no automatic retry.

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
uses the same sequence with a u32 byte count and UTF-8 text. Limits are 30 s
of speech, 16 KiB of text, 20 s to start and 15 s per exchange. The worker
disables core dumps and limits virtual address space to 1.5 GiB. Rust scratch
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

The ignored test uses the real sandbox and decodes the existing synthetic
clip twice through one process. It never opens Notes.
