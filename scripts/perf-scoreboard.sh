#!/usr/bin/env bash
# perf-scoreboard.sh — numbers for how fast the desktop is, kept build to build (#1600).
# Run on a test VM, in the desktop session, against the installed build:
#   scripts/perf-scoreboard.sh            # prints one JSON object, appends it to the history file
# Env: PERF_HISTORY (default ~/.local/state/yantrik/perf-history.jsonl), PERF_BUDGETS, IDLE_SECS (60),
#      RUNS (5), PERF_LAUNCH_<APP> to override a launch command (NOTES, TERMINAL, FILES, SETTINGS).
# Exits 1, naming measure, number and budget, when a measure is over its budget. Pure logic lives
# in perf_scoreboard.py (tested by perf-scoreboard-test/).
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PY="python3 $HERE/perf_scoreboard.py"
HISTORY="${PERF_HISTORY:-$HOME/.local/state/yantrik/perf-history.jsonl}"
BUDGETS="${PERF_BUDGETS:-$HERE/perf-budgets.conf}"
IDLE_SECS="${IDLE_SECS:-60}"; RUNS="${RUNS:-5}"
SKIPPED=()

# Process set: shell, compositor, every yantrik-* process.
pids() { pgrep -x labwc; pgrep -f 'yantrik-' ; } 
ticks() { local t=0 p; for p in $(pids | sort -u); do
  t=$((t + $(awk '{print $14+$15}' /proc/$p/stat 2>/dev/null || echo 0))); done; echo "$t"; }
rss_mb() { local k=0 p; for p in $(pids | sort -u); do
  k=$((k + $(awk '/VmRSS/{print $2}' /proc/$p/status 2>/dev/null || echo 0))); done; echo $((k / 1024)); }

# Boot: kernel start to the shell's first frame, from this boot's journal.
BOOT=$(journalctl -b -o short-monotonic --no-pager 2>/dev/null | $PY boot)
[ -n "$BOOT" ] || { BOOT=null; SKIPPED+=("boot: no shell first-frame line in the journal"); }

# Launch to first frame: request to the window appearing (wlrctl poll), median of RUNS.
declare -A CMD=([notes]="${PERF_LAUNCH_NOTES:-yantrik-notes}" [terminal]="${PERF_LAUNCH_TERMINAL:-yantrik-terminal}"
                [files]="${PERF_LAUNCH_FILES:-yantrik-files}" [settings]="${PERF_LAUNCH_SETTINGS:-yantrik-settings}")
LAUNCH="{"; sep=""
if command -v wlrctl >/dev/null 2>&1; then
  for app in notes terminal files settings; do
    samples=()
    for _ in $(seq "$RUNS"); do
      s=$(date +%s%N); ${CMD[$app]} >/dev/null 2>&1 &
      lp=$!; ok=
      for _ in $(seq 400); do wlrctl toplevel find "app_id:${CMD[$app]}" >/dev/null 2>&1 && { ok=1; break; }; sleep 0.01; done
      [ -n "$ok" ] && samples+=($(( ($(date +%s%N) - s) / 1000000 )))
      kill "$lp" 2>/dev/null; wait "$lp" 2>/dev/null; sleep 0.5
    done
    m=$($PY median "${samples[@]:-}"); [ -n "$m" ] || { m=null; SKIPPED+=("launch $app: window never appeared"); }
    LAUNCH+="$sep\"$app\":$m"; sep=","
  done
else SKIPPED+=("launch: wlrctl not installed"); fi
LAUNCH+="}"

# Idle CPU and memory over IDLE_SECS on an untouched desktop.
t0=$(ticks); sleep "$IDLE_SECS"; t1=$(ticks)
CPU=$($PY cpu "$t0" "$t1" "$IDLE_SECS"); RSS=$(rss_mb)

# Transition worst frame: needs labwc's debug lines from #1597.
SKIPPED+=("transition_worst_frame_ms: labwc debug lines from #1597 not landed")

SK=$(printf '%s\n' "${SKIPPED[@]}" | $PY -c 'import sys,json;print(json.dumps([l.strip() for l in sys.stdin if l.strip()]))' 2>/dev/null || echo '[]')
OUT=$(printf '{"ts":"%s","build":"%s","boot_ms":%s,"launch_ms":%s,"idle_cpu_pct":%s,"idle_rss_mb":%s,"transition_worst_frame_ms":null,"skipped":%s}' \
  "$(date -u +%FT%TZ)" "$(cat /etc/yantrik-release 2>/dev/null | head -1 | tr -d '"' || echo unknown)" "$BOOT" "$LAUNCH" "$CPU" "$RSS" "$SK")
echo "$OUT"
mkdir -p "$(dirname "$HISTORY")" && echo "$OUT" >> "$HISTORY"
TMP=$(mktemp); echo "$OUT" > "$TMP"; $PY check "$TMP" "$BUDGETS"; rc=$?; rm -f "$TMP"; exit $rc
