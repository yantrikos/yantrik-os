#!/usr/bin/env bash
# Renderer bench (#1599). For each Slint backend, two passes on a SCRATCH shell instance:
#
#   idle pass  : no SLINT_DEBUG_PERFORMANCE. The shell sits on the desktop for 10 s; we record
#                CPU % of one core and RSS. This is the "nothing at rest" number.
#   frame pass : SLINT_DEBUG_PERFORMANCE=refresh_full_speed (redraw on every refresh, so it must
#                never be on while idle is measured) for a fixed 10 s of driven activity (open and
#                close the launcher, step through Settings). Records process CPU seconds over those
#                10 s (the only measure the software renderer has), plus frames and frame times
#                where the renderer gives them.
#
# Table: backend, idle_cpu%, rss_MB, cpu_s, frames, median_ms, p95_ms, worst_ms. Empty cells: n/a.
#
# Frame times (YANTRIK_FRAME_BENCH=1, frame_bench.rs) cover the CPU side of a frame only: Slint's
# BeforeRendering..AfterRendering. They leave out the buffer swap and the GPU's own work, so on
# the GPU tier they read lower than what a person sees and are not a full Skia-vs-FemtoVG
# comparison. They include startup frames (the counter runs from process start). The software
# renderer has no rendering notifier, so its frame cells are n/a; use cpu_s there.
#
# Frames come from a best-effort grep of Slint's console output; n/a if it has no frame count.
#
# SCRATCH INSTANCE: each run starts its own shell with its own XDG_RUNTIME_DIR (a fresh temp dir,
# removed by a trap) and WAYLAND_DISPLAY set to the absolute path of the session's Wayland socket.
# It never stops or signals the session's shell. `yos` is pointed at the same temp dir.
# If the scratch shell exits within 2 s its last log lines are printed.
#
# Skia backends start only in a build made with: cargo build --release -p yantrik-ui --features skia
# There is no scroll action on the shell's control surface, so "scroll Settings" is stepping
# through Settings sections.
#
# Usage: scripts/renderer-bench.sh [shell-binary] [backend ...]
# Needs a running Wayland session (WAYLAND_DISPLAY, and XDG_RUNTIME_DIR for the session) and `yos`.
set -u
BIN="${1:-target/release/yantrik-ui}"; [ $# -gt 0 ] && shift
BACKENDS=("$@")
[ ${#BACKENDS[@]} -eq 0 ] && BACKENDS=(winit-software winit-femtovg winit-skia winit-skia-opengl winit-skia-software)

SESSION_RT="${XDG_RUNTIME_DIR:-}"
case "${WAYLAND_DISPLAY:-}" in
  /*) SOCK="$WAYLAND_DISPLAY" ;;
  "") SOCK="" ;;
  *)  SOCK="$SESSION_RT/$WAYLAND_DISPLAY" ;;
esac
[ -n "$SOCK" ] && [ -S "$SOCK" ] || { echo "no Wayland socket (WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-unset}); run inside a session" >&2; exit 2; }

RT=$(mktemp -d); chmod 700 "$RT"
PID=""; ACT=""
cleanup() { [ -n "$ACT" ] && kill "$ACT" 2>/dev/null; [ -n "$PID" ] && kill -TERM "$PID" 2>/dev/null; rm -rf "$RT"; }
trap cleanup EXIT

sh_yos() { XDG_RUNTIME_DIR="$RT" yos "$@" >/dev/null 2>&1; }
ticks() { awk '{print $14+$15}' "/proc/$PID/stat"; }
HZ=$(getconf CLK_TCK)

activity() {
  while :; do
    sh_yos act shell open_app name=launchpad; sleep 1.5
    sh_yos act shell show_screen screen=desktop; sleep 1
    sh_yos act shell show_screen screen=settings; sleep 1
    for sec in appearance ai desktop network privacy system; do
      sh_yos act shell show_screen screen=settings section=$sec; sleep 1.5
    done
    sh_yos act shell show_screen screen=desktop
  done
}

# start BACKEND LOGFILE [env...]: starts a scratch shell, sets PID, returns 1 if it died within 2 s.
start() {
  local b=$1 log=$2; shift 2
  env XDG_RUNTIME_DIR="$RT" WAYLAND_DISPLAY="$SOCK" SLINT_BACKEND="$b" "$@" "$BIN" >/dev/null 2>"$log" &
  PID=$!
  sleep 2
  if ! kill -0 "$PID" 2>/dev/null; then
    echo "  $b: scratch shell exited within 2 s; last log lines:" >&2
    tail -n 15 "$log" | sed 's/^/    /' >&2
    PID=""; return 1
  fi
  sleep 6   # settle
}
stop() { kill -TERM "$PID" 2>/dev/null; wait "$PID" 2>/dev/null; PID=""; }

printf '%-22s %9s %7s %7s %7s %9s %9s %9s\n' backend idle_cpu% rss_MB cpu_s frames median_ms p95_ms worst_ms
for b in "${BACKENDS[@]}"; do
  log=$(mktemp)
  # ---- idle pass: nothing driving it, no SLINT_DEBUG_PERFORMANCE ----
  if ! start "$b" "$log"; then
    printf '%-22s FAILED (see above)\n' "$b"; rm -f "$log"; continue
  fi
  t0=$(ticks); sleep 10; t1=$(ticks)
  idle=$(awk -v a="$t0" -v b="$t1" -v hz="$HZ" 'BEGIN{printf "%.1f",(b-a)/hz/10*100}')
  rss=$(awk '/VmRSS/{printf "%.0f",$2/1024}' "/proc/$PID/status")
  stop
  # ---- frame pass: forced redraw, fixed 10 s of activity ----
  : >"$log"
  if ! start "$b" "$log" YANTRIK_FRAME_BENCH=1 SLINT_DEBUG_PERFORMANCE=refresh_full_speed,console; then
    printf '%-22s %9s %7s %7s %7s %9s %9s %9s\n' "$b" "$idle" "$rss" n/a n/a n/a n/a n/a; rm -f "$log"; continue
  fi
  activity & ACT=$!
  c0=$(ticks); sleep 10; c1=$(ticks)
  kill "$ACT" 2>/dev/null; wait "$ACT" 2>/dev/null; ACT=""
  cpus=$(awk -v a="$c0" -v b="$c1" -v hz="$HZ" 'BEGIN{printf "%.1f",(b-a)/hz}')
  stop
  line=$(grep -o 'frame-bench: count.*' "$log" | tail -1)
  get() { echo "$line" | grep -o "$1=[0-9.]*" | cut -d= -f2; }
  frames=$(grep -oiE '[0-9]+ frames' "$log" | tail -1 | grep -oE '[0-9]+')
  m=$(get median_ms); p=$(get p95_ms); w=$(get worst_ms)
  printf '%-22s %9s %7s %7s %7s %9s %9s %9s\n' "$b" "$idle" "$rss" "$cpus" "${frames:-n/a}" "${m:-n/a}" "${p:-n/a}" "${w:-n/a}"
  rm -f "$log"
done
