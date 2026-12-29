# CPU speech replay for [#1786](https://github.com/yantrikos/yantrik-os/issues/1786)

[Parakeet and Nemotron follow-up](SHERPA.md) · [Original tables](RESULTS.md) · [Trial data](results/) · [Decision criteria agreed before testing](https://github.com/yantrikos/yantrik-os/issues/1786#issuecomment-8156328597)

At each noise level the 5,298 word observations in the detailed tables come
from three passes over the same 1,766 reference words.
Six of the seven native configurations across both sessions had identical error
counts on every pass. Only Vosk varied. The repeats measure timing variability.

| WSL CPU | WER % clean / +20 / +10 | Exact commands % clean / +20 / +10 | Clean p95 first / stable / final (ms) | Clean edits/100 |
|---|---|---|---|---|
| Vosk | 23.5 / 26.4 / 36.5 | 75.0 / 66.7 / 48.3 | 750 / 784 / 854 | 31.6 |
| Tiny sliding | 19.1 / 20.7 / 27.8 | 81.7 / 79.2 / 68.3 | 3728 / 5790 / 3320 | 92.9 |
| Tiny final | 19.1 / 20.7 / 27.8 | 81.7 / 79.2 / 68.3 | 5390 / 5386 / 2374 | 8.6 |
| Base final | 15.1 / 16.6 / 35.7 | 87.5 / 77.5 / 70.8 | 6234 / 6234 / 3646 | 8.2 |

| Virtual mixer | Hits / 100 | Before onset | False / 300 | False when echo says “stop” / 100 | False on other echo / 200 | p95 after end, hits only (ms) |
|---|---|---|---|---|---|---|
| Vosk grammar | 29 | 57 | 259 | 100 | 159 | 1540 |
| Vosk full | 3 | 0 | 100 | 100 | 0 | 830 |
| Tiny sliding | 1 | 0 | 89 | 89 | 0 | 2270 |

**Keep push-to-talk.** In this first comparison, no candidate reached 95% exact commands or ≤12% WER in clean speech. Vosk alone met the 1.5 s final deadline, but missed the 500 ms first-word target and revised too many words. Tiny sliding skipped 27,909 windows including discarded pending results. No interrupt path reached 99 hits with zero false stops. All configurations stayed within the measured CPU and RSS limits.

Base produced 218 insertions on six-word clip 263 at +10 dB on each pass, with finals of 46,196, 49,532 and 44,544 ms. The reported 35.7% WER includes this loop. Excluding that clip alone gives 23.1% (407 errors in 1,760 words per pass). No one-core winner to rerun. No hybrid measured. Neither final Whisper path met the deadline on its own.

This is a standalone experiment. No desktop changes, microphone, sound device, user speech,
network inference or permission actions. The only network operations are setup downloads.
The runner opens prepared public clips after explicit invocation. During transcription it draws “Listening” and
hypotheses into an offscreen image. It cannot test the shell's visible armed state, wake/key
gate, spoken Allow rejection, physical speakers, acoustic cancellation or compositor delays.

## What the columns measure

* Vosk reads partial text every 20 ms, retaining completed segments. Stream uses multilingual
  Whisper tiny in the desktop's Candle implementation. It schedules the trailing four seconds
  every 250 ms on the first available 20 ms boundary, with only one outstanding decode.
  It joins identical suffix/prefix words when the window rolls and replaces the text if there
  is no overlap. Skips include occupied slots and pending results discarded at finalization.
  At the endpoint it drains any pending decode and submits the full clip. Tiny and base
  start only at the endpoint. All three use Candle's prefix callback during final decoding.
* Clock zero is simulated playback start. Clean waveform RMS in 10 ms bins at or above
  5% of the peak bin estimates onset and end. Replay stops at end rounded up to a chunk
  plus 800 ms, retaining original tail where available and padding with zeros. The same
  endpoint is used in noise. This isolates decoding and the silence wait, omitting live
  VAD errors, early splits and missed endpoints. Max late measures chunk delivery lag.
* First and stable in the raw CSV are pipe-separated frame times **from clip start** in
  ms, with `-` for a missing match. Tables subtract each reference word's estimated end.
  On every changed frame we match normalized words in order via minimum edit distance.
  First is first appearance of a correct match, stable is the start of its last uninterrupted
  appearance through the final frame. A match can precede the estimated end. A missing word
  contributes to the missing count and has no latency observation. Final includes painting
  and the silence delay, measured from estimated speech end.
* Word ends are **estimates**, a deviation from the hand-marking plan. Single-word clips
  use the energy end. For sentences, [wav2vec2-base-960h](https://huggingface.co/facebook/wav2vec2-base-960h)
  (Apache-2.0, [ONNX conversion](https://huggingface.co/Xenova/wav2vec2-base-960h))
  aligns the clean reference by CTC Viterbi at 20 ms resolution. Last-letter emission
  can differ from acoustic offset, especially for unfamiliar accents and misread words.
  This extra model is used only for scoring. No candidate reads its output.
* The [scorer](run.py) retains English letters and internal apostrophes. It drops
  digits like “20” and treats “Mr.” and “I am” differently from “mister” and “I'm”.
  These formatting differences can count as errors even when the meaning is clear.
  This can penalize Whisper and Parakeet more than Vosk. The separate synthetic
  [request check](requests_test.py) normalizes some of these forms.
  S/I/D are substitutions, insertions
  and deletions against the supplied reference. WER is their sum divided by reference
  words. Exact command means the entire final word list matches. Edits count substitutions
  and removals between consecutive displayed lists, including final correction. P95 is
  nearest rank. Three independently shuffled passes reuse the same noise per clip and SNR.
  A pass repeats observations of the same people. It does not triple the sample size.
* Each interruption feeds a synthetic eSpeak NG 1.51 answer back into a virtual mixer.
  Random delay is 40–120 ms. Echo is at equal RMS or 10 dB below active command RMS.
  Each engine gets the same 100 distinct “stop” clips and 300 echo-only controls, including
  100 containing the word “stop”. The command clip begins at one second. Listen for four
  seconds, triggering on any visible stop, wait or cancel. Grammar uses these plus
  `[unk]`. A hit needs a trigger at or after estimated onset. Times run to the next
  20 ms output cut and exclude the subsequent 100 ms verification interval. The mixer
  zeros that interval and checks RMS below −50 dBFS. This is an ideal software mute,
  so these numbers exclude device buffering. Negative end-relative times may reflect
  background noise or a premature trigger. A miss gets no invented latency.
* CPU seconds divided by elapsed seconds gives cores. RSS sums the Python runner and
  its Candle worker when present, sampled every 100 ms. Idle is the runner before model
  load. Armed holds a loaded recognizer with no input. Active includes playback waits,
  scoring and the offscreen frame. Added peak subtracts idle peak. Load is one fresh
  process model load and recognizer initialization with no OS page-cache flush.

## Public inputs and attribution

No source audio, derived audio, word strings, speaker IDs or models are in these results.
The [preparation code](prepare.py) pins the Parquet revisions. Speech Commands and the
Vosk archive use versioned URLs whose contents could change. The download commands
do not verify file hashes. Only local RAM-backed
scratch holds the source and selected clips during the experiment. Resampling, downmixing,
DC removal, selection, tail padding, synthetic echo and seeded pink noise are local changes.
Clean is encoded as 0 in the CSV. At +20 and +10 dB, pink noise power is scaled over
the speech interval. Any peak gain adjustment applies equally to speech and noise.

* Pete Warden, Google, [Speech Commands v0.02](https://huggingface.co/datasets/google/speech_commands),
  CC BY 4.0. Twenty each of up, down, left, right, go, stop. Eighty more stop clips
  complete the interruption set. No accent labels.
* V. Panayotov et al., [LibriSpeech test-clean](https://www.openslr.org/12/), CC BY 4.0.
  28 excerpts. No accent inferred.
* Google, [OpenSLR 83](https://openslr.org/83/), CC BY-SA 4.0, via
  [english_dialects](https://huggingface.co/datasets/ylacombe/english_dialects).
  Eight sentences per self-reported dialect, from female splits only. The small groups
  describe these clips and cannot support population rankings.
* [Speechocean762](https://www.openslr.org/101/) by Speechocean and Northwestern
  Polytechnical University, CC BY 4.0 at source, via
  [mispeech](https://huggingface.co/datasets/mispeech/speechocean762). 60 sentences
  read by adult Mandarin-first-language learners of English.
* Carnegie Mellon University, [CMU ARCTIC](https://huggingface.co/datasets/MikhailT/cmu-arctic),
  © 2003 Carnegie Mellon University. [Original recording terms](https://huggingface.co/datasets/realnetworks-kontxt/arctic-hs/blob/main/data/cmu_non-us/LICENSE_human).
  Twelve different sentences per [Indian English speaker](https://huggingface.co/datasets/realnetworks-kontxt/arctic-hs/blob/main/data/cmu_non-us/speaker-metadata.csv)
  (aup, axb, gka, ksp, slp). [Svarah](https://huggingface.co/datasets/ai4bharat/Svarah)
  lists CC BY 4.0 but requires access, so it was omitted.
* [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) and
  [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) licence texts.

## Reproduce locally

WSL2 Ubuntu 24.04.1 on AMD Ryzen 9 5950X, Rust 1.92, Python 3.12.
Each configuration had two logical CPUs on separate physical cores, nice 15,
a 2 GiB virtual-address limit per process and a 4 GiB RSS watchdog for the pair.
The host itself was not a 4 GiB VM. Four configurations ran concurrently on distinct
core pairs (0,2 / 4,6 / 8,10 / 12,14). Interruptions use 0,2 after Vosk. Shared
caches, other host work and scheduling can affect times. For an isolated repeat,
run sequentially on two available CPUs. Use a private tmpfs, disable swapping if
physical memory residency must be guaranteed, and discard scratch when done.

The Vosk run used [small-en-us-0.15](https://alphacephei.com/vosk/models)
and [Vosk 0.3.45](https://pypi.org/project/vosk/0.3.45/), Apache-2.0.
[Candle 0.9.2](https://github.com/huggingface/candle)
(MIT or Apache-2.0) uses OpenAI's Apache-2.0 multilingual
[tiny](https://huggingface.co/openai/whisper-tiny)
and [base](https://huggingface.co/openai/whisper-base) checkpoints.
For a fresh run, `prepare.py` prints distinct speaker counts by group.
Use `wc -c` on the downloaded files to record their sizes.

From the repository root, with curl, unzip, espeak-ng and the standard workspace
build dependencies available, use a new private scratch directory. The measuring run
used desktop revision `764f1a1ac`. Compilation and model download are separate from replay.

```bash
set -eu
umask 077
d=$(mktemp -d)
a=$(mktemp -d /dev/shm/voice.XXXXXXXX)
trap 'find "$a" -maxdepth 1 -type f -delete && rmdir -- "$a"' EXIT
mkdir "$d/models" "$d/results"
python3 -m venv "$d/env"
source "$d/env/bin/activate"
pip install vosk==0.3.45 numpy==2.6.0 scipy==1.18.1 soundfile==0.14.0 \
  pyarrow==27.0.0 psutil==7.2.2 pillow==13.0.0 onnxruntime==1.32.0
nice -n 15 cargo build --locked --release -j4 -p yantrik-ml --no-default-features \
  --features api-llm,claude-cli,candle-stt
nice -n 15 rustc --edition=2021 -O bench/voice/candle.rs \
  --extern yantrik_ml=target/release/libyantrik_ml.rlib \
  -L dependency=target/release/deps -o "$d/candle"
cd bench/voice
export RAYON_NUM_THREADS=2 OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
export MKL_NUM_THREADS=1 MALLOC_ARENA_MAX=2 PYTHONDONTWRITEBYTECODE=1
curl -fsSL https://alphacephei.com/vosk/models/vosk-model-small-en-us-0.15.zip -o "$d/models/vosk.zip"
unzip -q "$d/models/vosk.zip" -d "$d/models"
for m in tiny base; do
  rev=169d4a4341b33bc18d8881c4b69c2e104e1cc0af
  if [ "$m" = base ]; then rev=e37978b90ca9030d5170a5c07aadb050351a65bb; fi
  mkdir "$d/models/$m"
  for f in config.json tokenizer.json model.safetensors; do
    curl -fsSL "https://huggingface.co/openai/whisper-$m/resolve/$rev/$f" -o "$d/models/$m/$f"
  done
done
url=https://huggingface.co/Xenova/wav2vec2-base-960h/resolve/a19f851b3d42865797e410752b4c570c871e4825
curl -fsSL "$url/onnx/model.onnx" -o "$d/models/align.onnx"
curl -fsSL "$url/vocab.json" -o "$d/models/vocab.json"
python -m unittest voice_tests
python prepare.py "$a"
python align.py "$d" "$a" "$d/results/ends.csv"
for name in vosk tiny base stream; do
  nice -n 15 taskset -c 0,2 python run.py "$d" "$a" "$name" "$d/results/$name"
done
for name in grammar vosk stream; do
  nice -n 15 taskset -c 0,2 python run.py "$d" "$a" "$name" "$d/results/stop-$name" --stop
done
python report.py "$d/results" > "$d/RESULTS.md"
```

To verify checked-in results without downloading anything, run
`python3 report.py results` from this directory and compare with RESULTS.md.
