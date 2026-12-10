#!/usr/bin/env bash
# Renderer bench (#1599). Starts the shell once per Slint backend with YANTRIK_FRAME_BENCH=1,
# drives the same ~20 s of activity, and prints: backend, median, 95th, worst, idle CPU %, RSS.
#
# Usage: scripts/renderer-bench.sh [shell-binary] [backend ...]
# Needs a running display, `yos` on PATH, and a build with renderer-skia.
# Backends that cannot start on this machine print "FAILED" in their row.
#
# Also measures by process CPU time, because the frame timer reports nothing on the CPU tier:
# the shell runs with SLINT_DEBUG_PERFORMANCE=refresh_full_speed (every refresh is a full-speed
# frame) and the table reports CPU seconds used over the whole run, plus frames if Slint's
# console output contains a frame count (best-effort grep, "n/a" otherwise).
# Skia backends only start in a build made with: cargo build --release -p yantrik-ui --features skia
#
# KNOWN GAPS: frame timings come from a Slint rendering notifier, which the software renderer
# does not support, so winit-software shows "n/a" for frame times (CPU % and RSS still work).
# There is no scroll action on the shell's control surface, so "scroll Settings" is replaced by
# stepping through Settings sections.
set -u
BIN="${1:-target/release/yantrik-ui}"; [ $# -gt 0 ] && shift
BACKENDS=("$@")
[ ${#BACKENDS[@]} -eq 0 ] && BACKENDS=(winit-software winit-femtovg winit-skia winit-skia-opengl winit-skia-software)

activity() {
  for _ in 1 2 3; do
    yos act shell open_app name=launchpad >/dev/null 2>&1; sleep 1.5
    yos act shell show_screen screen=desktop >/dev/null 2>&1; sleep 1
  done
  yos act shell show_screen screen=settings >/dev/null 2>&1; sleep 1
  for sec in appearance ai desktop network privacy system; do
    yos act shell show_screen screen=settings section=$sec >/dev/null 2>&1; sleep 1.5
  done
  yos act shell show_screen screen=desktop >/dev/null 2>&1
}

printf '%-22s %9s %9s %9s %9s %8s %8s %7s\n' backend median_ms p95_ms worst_ms idle_cpu% cpu_s frames rss_MB
for b in "${BACKENDS[@]}"; do
  log=$(mktemp)
  SLINT_BACKEND="$b" YANTRIK_FRAME_BENCH=1 SLINT_DEBUG_PERFORMANCE=refresh_full_speed,console "$BIN" >/dev/null 2>"$log" &
  pid=$!
  sleep 8
  if ! kill -0 "$pid" 2>/dev/null; then
    printf '%-22s FAILED to start (see %s)\n' "$b" "$log"; continue
  fi
  c0=$(awk '{print $14+$15}' /proc/$pid/stat)
  activity
  # Idle CPU over 10 s: utime+stime ticks delta.
  t0=$(awk '{print $14+$15}' /proc/$pid/stat); sleep 10; t1=$(awk '{print $14+$15}' /proc/$pid/stat)
  cpu=$(awk -v a="$t0" -v b="$t1" -v hz="$(getconf CLK_TCK)" 'BEGIN{printf "%.1f",(b-a)/hz/10*100}')
  rss=$(awk '/VmRSS/{printf "%.0f",$2/1024}' /proc/$pid/status)
  c1=$(awk '{print $14+$15}' /proc/$pid/stat)
  cpus=$(awk -v a="$c0" -v b="$c1" -v hz="$(getconf CLK_TCK)" 'BEGIN{printf "%.1f",(b-a)/hz}')
  kill -TERM "$pid"; wait "$pid" 2>/dev/null
  line=$(grep -o 'frame-bench: count.*' "$log" | tail -1)
  get() { echo "$line" | grep -o "$1=[0-9.]*" | cut -d= -f2; }
  frames=$(grep -oiE '[0-9]+ frames' "$log" | tail -1 | grep -oE '[0-9]+')
  printf '%-22s %9s %9s %9s %9s %8s %8s %7s\n' "$b" "$(get median_ms)" "$(get p95_ms)" "$(get worst_ms)" "$cpu" "$cpus" "${frames:-n/a}" "$rss"
  rm -f "$log"
done
