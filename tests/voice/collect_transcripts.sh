#!/usr/bin/env bash
# Collect real transcripts of the 18 phrases and the 60 sentences to leave alone (#1945).
#
# For Y, on the test machine. Nothing here is run in CI, and nothing it prints may be written by hand.
#
# What it does: speaks every line of crates/yantrik-say/tests/spoken_prompts.tsv with the Piper voice(s)
# the image ships, once clean and once with room noise added, and runs the shipped speech-to-text engine
# (`transcribe --scores`, crates/yantrik-ml) over each recording. The output is the table
# crates/yantrik-say/tests/spoken_transcripts.tsv:
#
#   id TAB kind TAB typed form TAB transcript TAB avg_logprob TAB no_speech_prob
#
# `cargo test -p yantrik-say --test spoken` then holds every row to the rule: a transcript of a sentence to
# leave alone is left alone, and a phrase is its own plan or the mind's, never another act.
#
# It also writes the report that the bar is chosen from (spoken_bar_report.txt): for the phrases and for the
# sentences left alone, the lowest, median and highest avg_logprob and the highest no_speech_prob. The bar
# `yantrik_say::heard::MEASURED_BAR` is set from that report by a person, and from nothing else.
#
# These are synthetic voices with noise added. They are not a person, and the bar is not a measured bar
# until it is also checked on a person's recordings.
#
# Needs: the `piper` binary, the voice .onnx files, ffmpeg, and `transcribe` (cargo build --release -p
# yantrik-ml --bin transcribe) with the Whisper model the image ships.
#
# Usage: collect_transcripts.sh [--voice MODEL.onnx]... [--model WHISPER_DIR] [--out FILE]
#   default voice: /opt/yantrik/models/tts/en_US-ljspeech-medium.onnx (the image ships one voice;
#   pass a second --voice to get the two the brief asks for)
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
prompts="$root/crates/yantrik-say/tests/spoken_prompts.tsv"
out="$root/crates/yantrik-say/tests/spoken_transcripts.tsv"
report="$root/crates/yantrik-say/tests/spoken_bar_report.txt"
whisper="/opt/yantrik/models/whisper"
voices=()
while [ $# -gt 0 ]; do
    case "$1" in
        --voice) voices+=("$2"); shift 2 ;;
        --model) whisper="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        *) echo "unknown argument $1" >&2; exit 2 ;;
    esac
done
[ ${#voices[@]} -gt 0 ] || voices=(/opt/yantrik/models/tts/en_US-ljspeech-medium.onnx)

for tool in piper ffmpeg; do
    command -v "$tool" >/dev/null || { echo "missing: $tool" >&2; exit 1; }
done
transcribe="${TRANSCRIBE:-$root/target/release/transcribe}"
[ -x "$transcribe" ] || { echo "build it first: cargo build --release -p yantrik-ml --bin transcribe" >&2; exit 1; }
for v in "${voices[@]}"; do [ -f "$v" ] || { echo "no voice $v" >&2; exit 1; }; done
[ -f "$whisper/model.safetensors" ] || { echo "no Whisper model in $whisper" >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT   # no recording is kept

printf '# collected by collect_transcripts.sh on %s; synthetic voices, not a person\n' "$(date -u +%FT%TZ)" > "$out"
n=0
while IFS=$'\t' read -r kind typed said; do
    case "$kind" in ''|'#'*) continue ;; esac
    n=$((n + 1))
    vi=0
    for voice in "${voices[@]}"; do
        vi=$((vi + 1))
        printf '%s' "$said" | piper --model "$voice" --output_raw > "$work/say.raw" 2>/dev/null
        rate="$(sed -n 's/.*"sample_rate": *\([0-9]*\).*/\1/p' "$voice.json" | head -1)"
        rate="${rate:-22050}"
        for room in clean noisy; do
            if [ "$room" = clean ]; then
                ffmpeg -loglevel error -y -f s16le -ar "$rate" -ac 1 -i "$work/say.raw" -f f32le -ar 16000 -ac 1 "$work/in.f32"
            else
                # Room noise about 18 dB under the voice, one second of silence either side.
                ffmpeg -loglevel error -y -f s16le -ar "$rate" -ac 1 -i "$work/say.raw" \
                    -f lavfi -i "anoisesrc=color=pink:amplitude=0.02:sample_rate=$rate" \
                    -filter_complex "[0:a]adelay=1000|1000,apad=pad_dur=1[v];[v][1:a]amix=inputs=2:duration=shortest:normalize=0" \
                    -f f32le -ar 16000 -ac 1 "$work/in.f32"
            fi
            line="$("$transcribe" --model "$whisper" --scores "$work/in.f32" 2>/dev/null | head -1 || true)"
            avg="$(printf '%s' "$line" | cut -f1)"; nsp="$(printf '%s' "$line" | cut -f2)"; text="$(printf '%s' "$line" | cut -f3-)"
            printf '%03d-v%d-%s\t%s\t%s\t%s\t%s\t%s\n' "$n" "$vi" "$room" "$kind" "$typed" "$text" "${avg:-nan}" "${nsp:-nan}" >> "$out"
        done
    done
done < "$prompts"

# The report the bar is chosen from.
awk -F'\t' '
  /^#/ || NF < 6 { next }
  { k = $2; a = $5 + 0; s = $6 + 0; n[k]++; la[k, n[k]] = a; if (!(k in maxs) || s > maxs[k]) maxs[k] = s }
  END {
    for (k in n) {
      m = n[k]
      for (i = 1; i <= m; i++) v[i] = la[k, i]
      for (i = 2; i <= m; i++) { x = v[i]; j = i - 1; while (j >= 1 && v[j] > x) { v[j + 1] = v[j]; j-- } v[j + 1] = x }
      printf "%s: %d rows, avg_logprob lowest %.3f median %.3f highest %.3f, no_speech_prob highest %.3f\n", k, m, v[1], v[int((m + 1) / 2)], v[m], maxs[k]
    }
  }' "$out" > "$report"
cat "$report"
echo "wrote $out"
echo "now: cargo test -p yantrik-say --test spoken"
