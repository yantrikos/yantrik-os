# Follow-up to [#1786](https://github.com/yantrikos/yantrik-os/issues/1786#issuecomment-8179463449)

[All measurements](SHERPA_RESULTS.md) · [Numeric inputs](sherpa_results/) · [Original setup](README.md)

The native rows pool 5,298 word observations per noise level from three passes
over the same 1,766 words. All three configurations repeated their error counts exactly.
Emulation used one pass. The synthetic desktop check is separate.

| CPU configuration | Word error % clean / +20 / +10 | Exact clean commands | Clean p95 final | Desktop matches / 120 clean / +20 / +10 |
|---|---|---|---|---|
| Parakeet, 2 threads | 7.7 / 8.5 / 10.7 | 83.3% | 1,272 ms | 110 / 105 / 94 |
| Parakeet, 4 threads | 7.7 / 8.5 / 10.7 | 83.3% | 1,133 ms | 110 / 105 / 94 |
| Nemotron 160 ms, 2 threads | 12.6 / 14.2 / 16.9 | 33.3% | 924 ms | 14 / 14 / 7 |
| Parakeet, emulated Ivy Bridge | 7.7 / 8.4 / 10.5 | 82.5% | unpaced | public clips only |

**Try Parakeet for spoken sentences with push-to-talk.** On the 180 clean sentences
(1,646 reference words), Parakeet had 7.0% word error against 15.2% for Whisper base.
The two-thread run added 977 MiB against a 1,024 MiB budget, with a whole-process
peak of 1,112 MiB. Base added 520 MiB. These are two deployment options measured
in different sessions with different runtimes and precision. We used int8 Parakeet
in sherpa-onnx and [full-precision Whisper base](../../crates/yantrik-ml/src/stt/candle_whisper.rs#L102) in Candle.

**Short commands are too close to call.** Clean command word error was 17.5% for
Parakeet and 14.2% for base. Both fell short of 95% exact commands.

| Exact matches per 120 one-word commands | Clean | +20 dB | +10 dB |
|---|---|---|---|
| Parakeet, either thread count | 100 | 91 | 84 |
| Whisper base | 105 | 93 | 85 |

Parakeet returns only final text. Its warm two-thread p95 of 1,272 ms leaves
228 ms for the Mind and first audible reply under the 1.5 s goal. Measure the
whole path before promising response time.

Whisper base did not run on the 40 synthetic desktop phrases, so there is no
base comparison for Parakeet's 110/120 clean matches.

The desktop column measures preserved request content on synthetic speech. It cannot establish what a Mind would do. With no added leading silence, Nemotron lost “not” on all six clean negative requests. Adding 300 ms of **zeros before** speech raised clean request matches to 87/120 and preserved all six negatives. Zeros after speech left 14/120 with six missing negatives. Test that sensitivity with real speech before making any streaming choice. No candidate qualifies for automatic actions.

## What was measured

* The original 300 public human clips, reference timestamps, pink noise, three shuffled
  passes, 20 ms clock, offscreen paint and estimated end plus 800 ms of silence.
  Each native row is checked against the original Vosk schedule by clip, group, word
  count, noise condition, pass and speech endpoints. As in the original report,
  a correct word's time is measured only if it appeared. The shared scorer accepts
  letters and internal apostrophes. Numerals in recognized text are omitted by that
  scorer, so number-sensitive requests have a separate check. See the
  [scoring limits](README.md#what-the-columns-measure) for short forms and digits.
* Parakeet TDT v3 int8 is final only. One CPU decode starts at the endpoint, on two or
  four threads. First and stable are times of the final paint relative to individual
  word ends. For a native streaming comparison we chose the English Nemotron 160 ms
  int8 checkpoint to leave some of the 500 ms budget for decoding. It receives every
  20 ms chunk, drains ready results and flushes at the same endpoint. This is one
  streaming candidate. No other checkpoint ranking or echo cancellation test is implied.
* The separate request check feeds 40 fixed desktop phrases to three eSpeak NG 1.51
  voices (en-us, en-gb+f3, en-gb-scotland), clean and at +20 and +10 dB. One unpaced
  pass per configuration. The two Parakeet runs used separate invocations of
  `requests_test.py` with two and four threads. They produced identical files
  because the order is fixed and all 360 match and negation outcomes agreed.
  The report reads one file per configuration. Each condition covers the same
  40 requests in three voices. No recordings or transcript strings are stored
  in the CSVs. Request and
  voice are one-based indices into requests_test.py. The separate content check
  normalizes punctuation, two contractions, common numeric spellings and percent signs.
  It drops a, the and please, then compares all other tokens in order. It penalizes
  some valid paraphrases. Missing negation counts how often the two negative requests
  lost “not”, even if other words also changed. This checks what reached the text
  boundary. The actual Mind, routing, permissions and actions were never invoked.
  The desktop's [confidence gate](../../crates/yantrik-say/src/heard.rs) has no
  measured threshold in this revision.
* The [sherpa streaming example](https://github.com/k2-fsa/sherpa-onnx/blob/master/c-api-examples/streaming-nemotron-c-api.c)
  adds 300 ms of zeros at the end. Our common runner already supplies a silence
  interval. To test whether padding matters, we added either 300 ms before or
  300 ms after each clean command and synthetic request, unpaced, Nemotron only.
  Leading zeros are simulated. This does not authorize pre-wake capture.
* QEMU 8.2.2 user mode with the IvyBridge CPU profile runs only Parakeet and its
  Python interpreter with two threads. The native parent feeds the same PCM over
  pipes for all 900 conditions of pass one. No AVX2, no guest OS, no access to
  another machine. Compare error counts only. Identical S/I/D counts can still
  describe different words. Emulation cannot predict the older machine's latency.
* Same WSL host as the original. Native processes ran concurrently at nice 15 with
  CPU affinity 8,10 (Parakeet two), 0,2,4,6 (four) and 12,14 (Nemotron two), with
  a 4 GiB address limit apiece. The emulated process at nice 19 used 1,3, sharing
  physical cores with the four-thread run. Synthetic checks followed each native
  process on its own pair or quartet. Host load and SMT contention limit any claim
  about scaling. Lag reports how late chunk delivery actually ran. Active cores
  include the real-time replay waits. No processor-only speedup is inferred.

## Models

[sherpa-onnx 2.0.4](https://github.com/k2-fsa/sherpa-onnx) (Apache-2.0) on CPU with
128 features and greedy decoding. No checkpoints or audio in this branch.

* [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3),
  NVIDIA, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
  [Converted int8 checkpoint](https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8).
* [Nemotron Speech Streaming 0.6B](https://huggingface.co/nvidia/nemotron-speech-streaming-en-0.6b),
  NVIDIA, [NVIDIA Open Model License](https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/).
  The [converted int8 checkpoint](https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-speech-streaming-en-0.6b-160ms-int8-2026-04-25)
  lists no licence of its own. Verify the terms for the converted files before shipping.

## Reproduce

Run from bench/voice. Use the Python environment and private scratch setup from
[the first replay](README.md) through `python prepare.py "$a"`. Skip Cargo, Rust,
the previous model downloads and alignment. The committed results/ends.csv supplies
the fixed reference. Use a fresh output folder and an installed qemu-x86_64-static
or point QEMU at an extracted Ubuntu qemu-user-static executable. No system changes
are needed. For clarity these commands run sequentially. Adjust CPU IDs to match
the host. Keep the cleanup trap from the original setup.

```bash
pip install sherpa-onnx==2.0.4
python -m unittest voice_tests sherpa_tests
for name in parakeet nemotron; do
  if [ "$name" = parakeet ]; then
    model=csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8
    rev=1b9656b62082e659d631466eedad15e7fa75b2e0
  else
    model=csukuangfj2/sherpa-onnx-nemotron-speech-streaming-en-0.6b-160ms-int8-2026-04-25
    rev=237e551abd7a411ef92d3595454d9f6ab5fe7d6c
  fi
  mkdir "$d/$name"
  for f in encoder.int8.onnx decoder.int8.onnx joiner.int8.onnx tokens.txt; do
    curl -fsSL --retry 3 "https://huggingface.co/$model/resolve/$rev/$f" -o "$d/$name/$f"
  done
done
mkdir "$d/out"
for config in parakeet2 parakeet4 nemotron2; do
  name=${config%?}
  n=${config#"$name"}
  cpus=0,2
  if [ "$n" = 4 ]; then cpus=0,2,4,6; fi
  nice -n 15 taskset -c "$cpus" python sherpa.py "$d" "$a" "$name" "$n" "$d/out/$config"
  nice -n 15 taskset -c "$cpus" python requests_test.py "$d" "$name" "$n" "$d/out/desk-$config.csv"
done
nice -n 19 taskset -c 1,3 python ivy.py "$d" "$a" "$d/out/ivy.csv" "${QEMU:-qemu-x86_64-static}"
python padding.py "$d" "$a" "$d/out/padding.csv"
python padding.py "$d" "$d/out/desk-padding.csv"
python sherpa_report.py "$d/out" > "$d/SHERPA_RESULTS.md"
```

To reproduce just the tables, run `python3 sherpa_report.py sherpa_results`.
