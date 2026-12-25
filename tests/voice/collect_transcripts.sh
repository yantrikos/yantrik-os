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
#   id TAB kind TAB typed form TAB transcript TAB avg_logprob TAB no_speech_prob TAB min_token_logprob
#      TAB quiet_before_ms TAB speech_at_end
#
# The last two are what the shell's own detector makes of the recording (`cargo run -p yantrik-companion --example
# shell_hears`, a held press): the quiet before the first word and whether speech was still going at the end. A row
# it would refuse is the mind's in the report and does not decide the bar.
#
# A transcript the engine left empty is written `<nothing heard>` with `-` for the scores (never `nan`, which a
# reader takes for the best score there is), and is counted apart in the report.
#
# `cargo test -p yantrik-say --test spoken` then holds every row to the rule: a transcript of a sentence to
# leave alone is left alone, and a phrase is its own plan or the mind's, never another act.
#
# It also writes the report that the bar is chosen from (spoken_bar_report.txt), by `cargo run -p yantrik-say
# --example spoken_report`: every row is a right act (the plan of the typed form), a wrong act (any other plan)
# or the mind's; the report gives the best score among the wrong acts and the share of right acts above it,
# for the average and for the lowest single token. What the bar must separate is a right act from a wrong act,
# not phrases from sentences: both are spoken as clearly. `yantrik_say::heard::MEASURED_BAR` is set from that
# report by a person, and from nothing else.
#
# Besides the 18 phrases and 60 sentences it speaks the near misses (13/30, 15/50, 14/40, 60/16, mute/unmute),
# refusals ("Don't lock my computer."), each phrase with the first 100, 200 and 300 ms of its sound cut off (the
# sound, not the text; the cut rows do not decide the bar, the shell refuses them for having no quiet before), and
# two sentences with a second of quiet between them.
#
# These are synthetic voices with noise added. They are not a person, and the bar is not a measured bar
# until it is also checked on a person's recordings.
#
# Needs: the `shell_hears` example (cargo build --release -p yantrik-companion --example shell_hears), the `piper` binary, the voice .onnx files, ffmpeg, and `transcribe` (cargo build --release -p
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

for tool in piper ffmpeg cargo; do
    command -v "$tool" >/dev/null || { echo "missing: $tool" >&2; exit 1; }
done
transcribe="${TRANSCRIBE:-$root/target/release/transcribe}"
[ -x "$transcribe" ] || { echo "build it first: cargo build --release -p yantrik-ml --bin transcribe" >&2; exit 1; }
shell_hears="${SHELL_HEARS:-$root/target/release/examples/shell_hears}"
[ -x "$shell_hears" ] || { echo "build it first: cargo build --release -p yantrik-companion --example shell_hears" >&2; exit 1; }
for v in "${voices[@]}"; do [ -f "$v" ] || { echo "no voice $v" >&2; exit 1; }; done
[ -f "$whisper/model.safetensors" ] || { echo "no Whisper model in $whisper" >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT   # no recording is kept

# Every program inside the loop reads nothing from the loop's input: the prompts come in on fd 3, ffmpeg gets
# -nostdin, the rest </dev/null, so none of them eats a row.
say() { # say VOICE TEXT -> raw s16le on stdout
    printf '%s' "$2" | piper --model "$1" --output_raw 2>/dev/null
}

printf '# collected by collect_transcripts.sh on %s; synthetic voices, not a person\n' "$(date -u +%FT%TZ)" > "$out"
n=0
while IFS=$'\t' read -r kind typed said <&3; do
    case "$kind" in ''|'#'*) continue ;; esac
    n=$((n + 1))
    vi=0
    for voice in "${voices[@]}"; do
        vi=$((vi + 1))
        rate="$(sed -n 's/.*"sample_rate": *\([0-9]*\).*/\1/p' "$voice.json" | head -1)"
        rate="${rate:-22050}"
        case "$kind" in
            pause)
                # Two sentences with a second of quiet between them.
                first="${said%%|*}"; second="${said#*|}"
                { say "$voice" "$first"; head -c $((rate * 2)) /dev/zero; say "$voice" "$second"; } > "$work/say.raw" </dev/null
                ;;
            cut)
                # The sound is cut by a fixed 100, 200 and 300 ms from the front, not by the length of the first word.
                say "$voice" "$said" > "$work/full.raw" </dev/null
                ;;
            *) say "$voice" "$said" > "$work/say.raw" </dev/null ;;
        esac
        cuts="0"; [ "$kind" = cut ] && cuts="100 200 300"
        for cutms in $cuts; do
        if [ "$kind" = cut ]; then
            tail -c +$(( rate * 2 * cutms / 1000 / 2 * 2 + 1 )) "$work/full.raw" > "$work/say.raw"
        fi
        # A cut row is someone who spoke at once: no quiet before the cut sound.
        lead=1000; [ "$kind" = cut ] && lead=0
        for room in clean noisy; do
            if [ "$room" = clean ]; then
                # One second of quiet either side, as the shell hears a held press whose speaker waits for the light.
                ffmpeg -nostdin -loglevel error -y -f s16le -ar "$rate" -ac 1 -i "$work/say.raw" \
                    -af "adelay=$lead|$lead,apad=pad_dur=1" -f f32le -ar 16000 -ac 1 "$work/in.f32" </dev/null
            else
                # Room noise about 18 dB under the voice, one second of silence either side.
                ffmpeg -nostdin -loglevel error -y -f s16le -ar "$rate" -ac 1 -i "$work/say.raw" \
                    -f lavfi -i "anoisesrc=color=pink:amplitude=0.02:sample_rate=$rate" \
                    -filter_complex "[0:a]adelay=$lead|$lead,apad=pad_dur=1[v];[v][1:a]amix=inputs=2:duration=shortest:normalize=0" \
                    -f f32le -ar 16000 -ac 1 "$work/in.f32" </dev/null
            fi
            # avg_logprob TAB no_speech_prob TAB min_token_logprob TAB text, first window.
            line="$("$transcribe" --model "$whisper" --scores "$work/in.f32" 2>/dev/null </dev/null | head -1 | tr -d '\r' || true)"
            avg="$(printf '%s' "$line" | cut -f1)"; nsp="$(printf '%s' "$line" | cut -f2)"
            mintok="$(printf '%s' "$line" | cut -f3)"; text="$(printf '%s' "$line" | cut -f4-)"
            if [ -z "$text" ]; then
                text='<nothing heard>'; avg='-'; nsp='-'; mintok='-'
            fi
            # What the shell's own detector makes of the same recording: quiet before the first word, speech at the end.
            heard="$("$shell_hears" "$work/in.f32" 2>/dev/null </dev/null || printf -- '-\t0')"
            id="$(printf '%03d-v%d-%s' "$n" "$vi" "$room")"
            [ "$kind" = cut ] && id="$id-cut${cutms}"
            printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$id" "$kind" "$typed" "$text" "$avg" "$nsp" "$mintok" "$heard" >> "$out"
        done
        done
    done
done 3< "$prompts"

# The report the bar is chosen from.
(cd "$root" && cargo run -q -p yantrik-say --example spoken_report -- "$out") > "$report"
cat "$report"
echo "wrote $out"
echo "now: cargo test -p yantrik-say --test spoken"
