# Listening for Yantrik · #1786, slice 2

## Try the desktop

Press **Super+Shift+Space** or the Lens microphone. This starts one push-to-talk request. Finish it or press Cancel. Above the composer, choose **Listen for Yantrik** with a pointer. The first press alone never arms the detector. The top bar shows **Listening for Yantrik** while armed. Close the Lens, wait a beat and say “Yantrik, open my notes” or “Yantrik”, pause and ask. At wake the bar lights **Mic on** and the Lens opens. The current mind receives only the same spoken text turn as push-to-talk. A pending approval blocks a wake. Speech cannot press Allow.

**Push to talk** stops the detector. **Microphone off** or a click on the top-bar indicator stops both voice paths. To turn voice back on, open the Lens, then choose a mode. This switch governs the shell's voice input. It never changes the machine's audio settings. A muted default input also blocks listening. Wake consent lasts only on this desktop. Lock, Private mode, leaving the desktop, a detected input mute, an input error, or cancelling a turn clears it. Reopening a session never arms it. The desktop's own read-aloud playback invalidates the listening interval. New playback paths must hold the same `voice::Playback` guard for their full duration.

## What runs

- The shell starts one CPAL input after the explicit click. Its callback and worker both check the current privacy interval. The input queue fails closed above 250 ms of backlog. The detector keeps 32 ms of PCM and a rolling 972 ms of frequency features, all in memory. It evaluates a 20-band log-mel window every 20 ms. A gap before the word and three consecutive scores at or above the threshold are required.
- On detection the worker drops the detector and promotes the same stream to a bounded request. The consumed context never enters Whisper. The chosen mind is captured at wake, then checked again on delivery. Only a completed request can load the speech model on this path. Six seconds without enough speech ends an empty wake. The existing 30 s capture limit still applies.
- With wake off there is no keyword thread or audio stream between presses. There is no socket action, file injection path, recording or transcript of ambient audio. A wake word is **not authentication**. Another person or a recording saying the word could wake the system.

## Model and provenance

`crates/yantrik-wake/src/yantrik.f32` contains 8,601 little-endian float32 parameters (34,404 bytes). SHA-256 `9be713072698485ae075d69397bdb00f9dce35f249708b5c8ee2f02007f7b9e7`. The two temporal convolutions and two dense layers run directly in Rust. RustFFT was already in the workspace lockfile. The weights ship inside the shell.

The [MIT license](LICENSE) covers the new training scripts, original prompt set, trained weights and synthetic `yan-trick.pcm` test fixture. The rest of the repository keeps its existing licensing. No pretrained detector, personal recordings or downloaded corpus were used. Training used Python 3.12, NumPy 2.4.3, PyTorch 2.10 CPU operations and [CMU Flite 2.2](https://github.com/festvox/flite/blob/master/COPYING) (Ubuntu libflite1 2.2-6build3). The four built-in voices are [SLT](https://github.com/festvox/flite/blob/master/lang/cmu_us_slt/cmu_us_slt.c), [RMS](https://github.com/festvox/flite/blob/master/lang/cmu_us_rms/cmu_us_rms.c), [AWB](https://github.com/festvox/flite/blob/master/lang/cmu_us_awb/cmu_us_awb.c) and [KAL16](https://github.com/festvox/flite/blob/master/lang/cmu_us_kal16/cmu_us_kal16.c). Flite and its voices retain CMU's permissive terms. No Flite executable, code or voice weights ship with this detector.

The trainer generates 72,000 windows with varied pronunciations, speeds, room reflections, background voices, noise, key clicks and similar-sounding words. One third contain a target ending near the window boundary. The binary uses the tensor order in `train.py`. The trainer fixes seed 1786. Numerical results can vary with the libraries and processor. Run these from the repository root on Linux. The scripts write outputs in the tools directory so they never replace the shipped model during evaluation.

```sh
cargo test --locked -p yantrik-wake
cargo build --release --locked -p yantrik-wake --example score
score="$(realpath "${CARGO_TARGET_DIR:-target}/release/examples/score")"
cd tools/voice-wake
OPENBLAS_NUM_THREADS=1 python3 evaluate.py "$score"
# Optional rebuild, independent of the evaluation above
OPENBLAS_NUM_THREADS=1 python3 train.py
python3 synth.py
sha256sum yantrik.f32 yan-trick.pcm
```

## Local measurements

The CPU scorer ran on a Ryzen 9 5950X under WSL. Four Flite voices each supplied 35 standalone and 35 joined trials (seven pronunciations, five rates) and five minutes apiece of regular speech, overlapping TV-like speech and simulated keys. The negative prompts differ from the training prompts. The voices and keyword spellings overlap training. These are calibration figures.

| Log-odds cutoff | Misses / 280 | Speech false wakes / 20 min | TV-like / 20 min | Keys / 20 min |
| --- | ---: | ---: | ---: | ---: |
| 4 | 1 | 1 | 2 | 0 |
| 5 | 3 | 1 | 0 | 0 |
| **6** | **11** | **0** | **0** | **0** |

Six was the lowest tested whole-number cutoff with zero false wakes in that hour. It missed 6/140 standalone and 5/140 joined trials. Zero observed events over 20 minutes in each class is weak evidence for a real hourly rate. Detector processing took 0.055–0.061% of audio duration in optimized, single-threaded replay. That excludes device, thread scheduling and UI overhead.

A separate local test used three Windows System.Speech voices (David Desktop, Zira Desktop and Mark), excluded from training and distribution. Five prompts at rates −1, 0 and +1 included “Yantrik”, “Yan trick”, “Yawn trick” and the first two followed by “open my notes”. **13 of 45 trials missed**. The same voices had no false detections in 733 seconds of unrelated speech. The variation across voices warrants live testing before wider use.

## Y's Mac mini walk

1. Confirm the unarmed C920 is idle, verify both push-to-talk keys and the launcher, then try the steps above. Test switching minds during capture. Verify lock, Private mode, the hard off switch and muting during speech all discard that request. Verify no automatic restart on unlock or unmute. Test the desktop's own playback, a speaker playing a video and a pending approval.
2. At normal distance tally at least 20 standalone and 20 joined trials. Count visible wakes and correct transcripts separately. Test each negative class for a timed interval and report false wakes divided by hours per class. Record misses by speaker and rate. Keep recordings off.
3. Measure one-core CPU of the actual shell for equal idle intervals with wake off and on, including the capture thread. For example, use `pidstat -u -p "$(pgrep -n -x yantrik-ui)" 1 120` without CPU normalization. Compare the delta with the 3–5% budget. Record the CPU model, device and sample rate.
4. For reproducible replay, the optional test-only scorer reads mono signed little-endian PCM16 from standard input at the supplied rate. For example, `"$score" 16000 < synthetic.pcm`. It reports trigger times, counts, hits per hour and detector processing time. It has no microphone access or dispatch path. Use the desktop for the live check. The Mac, C920, real speaker playback and human miss rates remain unmeasured here.
