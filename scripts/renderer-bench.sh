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
# TEST MACHINES ONLY. The scratch shell is a second shell in the person's own home: it shares
# their config, state and the approvals store with the session's shell (not checked what a second
# instance does to those files), and its window covers the session's shell on screen while it
# runs. Run it on a spare VM, not on a machine someone is using. No separate home is built.
#
# SESSION LOCK: a new shell starts locked, and its lock client would take the session lock on the
# REAL compositor (it is given the real Wayland socket), leaving the person's session locked. So
# the script refuses to run unless /etc/yantrik/bench-open exists. It is a root-owned marker (same
# rules as /etc/yantrik/start-open), and only honored together with YANTRIK_FRAME_BENCH=1, which
# the script sets: an administrator of a test machine creates it deliberately
# (`sudo install -m 644 /dev/null /etc/yantrik/bench-open`); an installed machine has none, and a
# mind or an accident cannot make one. At the end the script checks that no new `yantrik-lock`
# process appeared since the start and says so loudly (exit 3) if one did.
#
# Table: backend, idle_cpu%, rss_MB, cpu_s, frames, median_ms, p95_ms, worst_ms. Empty cells: n/a.
#
# Frame times (YANTRIK_FRAME_BENCH=1, frame_bench.rs) cover the CPU side of a frame only: Slint's
# BeforeRendering..AfterRendering. They leave out the buffer swap and the GPU's own work, so on
# the GPU tier they read lower than what a person sees and are not a full Skia-vs-FemtoVG
# comparison. They cover only the frame window (SIGUSR1 clears start-up and rest). The software
# renderer has no rendering notifier, so its frame cells are n/a; use cpu_s there.
#
# frames is the frame bench's own count= line where there is one, else a best-effort grep of
# Slint's console output; n/a otherwise.
#
# SCRATCH INSTANCE: each run starts its own shell with its own XDG_RUNTIME_DIR (a fresh temp dir,
# removed by a trap) and WAYLAND_DISPLAY set to the absolute path of the session's Wayland socket.
# It never stops or signals the session's shell. `yos` is pointed at the same temp dir.
# If the scratch shell exits within 2 s its last log lines are printed.
#
# BACKEND CONFIRMATION: a row has numbers only when the shell's own log confirms it runs the
# backend asked for: "Renderer set explicitly" naming it, and for the GPU backends also
# `frame-bench: graphics_api=` (the API the renderer reports at setup: OpenGL, Vulkan or WGPU).
# A log with "unrecognized renderer" or "falling back" is never confirmed. A Skia backend in a build without the
# `skia` feature logs an error and falls back; that row prints `not built`. Anything else the log
# does not confirm prints `unconfirmed`.
#
# IDLE WINDOW: starts after the shell has logged "Starting Yantrik OS desktop shell" (main.rs, the
# line just before the event loop starts and the window is shown; waited for up to 20 s), plus a
# FIXED 10 s wait, which is a guess at how long first paint and start-up work take, not a
# measurement. Once #1602 is merged the wait should move to its `shell-ready` line, and the fixed
# wait can shrink.
#
# FRAME WINDOW: only the driven activity. The script sends SIGUSR1 to the shell just before the
# activity (the frame bench clears its samples) and SIGTERM after it (prints, exits), so start-up
# and rest never reach the table. `frames` is that window's sample count.
#
# LOCK SCREEN: a new shell starts locked ("Starting locked") unless the machine is a live image,
# declared open at boot, or the account has no password. A locked shell has no desktop for the
# activity to act on, so the frame pass then only measures the lock screen. The script detects
# that, prints "FRAME PASS RAN ON THE LOCK SCREEN" under the table, and marks the row with `*`.
# Making the frame pass meaningful needs a way to sign in the scratch instance (not built).
#
# Skia backends start only in a build made with: cargo build --release -p yantrik-ui --features skia
# There is no scroll action on the shell's control surface, so "scroll Settings" is stepping
# through Settings sections.
#
# Usage: scripts/renderer-bench.sh [shell-binary] [backend ...]
# Needs a running Wayland session (WAYLAND_DISPLAY, and XDG_RUNTIME_DIR for the session) and `yos`.
set -u
if [ $# -gt 0 ]; then BIN="$1"; shift
elif [ -x /opt/yantrik/bin/yantrik-ui ]; then BIN=/opt/yantrik/bin/yantrik-ui
else BIN=target/release/yantrik-ui; fi
BACKENDS=("$@")
[ ${#BACKENDS[@]} -eq 0 ] && BACKENDS=(winit-software winit-femtovg winit-skia winit-skia-opengl winit-skia-software)

SESSION_RT="${XDG_RUNTIME_DIR:-}"
case "${WAYLAND_DISPLAY:-}" in
  /*) SOCK="$WAYLAND_DISPLAY" ;;
  "") SOCK="" ;;
  *)  SOCK="$SESSION_RT/$WAYLAND_DISPLAY" ;;
esac
[ -n "$SOCK" ] && [ -S "$SOCK" ] || { echo "no Wayland socket (WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-unset}); run inside a session" >&2; exit 2; }

if [ ! -e /etc/yantrik/bench-open ]; then
  echo "refusing to run: /etc/yantrik/bench-open is missing, so the scratch shell would start locked and lock this session." >&2
  echo "On a TEST machine: sudo install -m 644 /dev/null /etc/yantrik/bench-open  (root-owned; remove it afterwards)" >&2
  exit 2
fi
locks_before=$(pgrep -cx yantrik-lock || true)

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
  env XDG_RUNTIME_DIR="$RT" WAYLAND_DISPLAY="$SOCK" SLINT_BACKEND="$b" NO_COLOR=1 "$@" "$BIN" >"$log" 2>&1 &
  PID=$!
  sleep 2
  if ! kill -0 "$PID" 2>/dev/null; then
    echo "  $b: scratch shell exited within 2 s; last log lines:" >&2
    tail -n 15 "$log" | sed 's/^/    /' >&2
    PID=""; return 1
  fi
  # Wait for the shell's own start line (up to 20 s), then a fixed wait: start-up is not rest.
  for _ in $(seq 1 18); do grep -q 'Starting Yantrik OS desktop shell' "$log" && break; sleep 1; done
  sleep 10   # fixed wait: a guess, see IDLE WINDOW above
}
# confirmed LOG BACKEND: prints ok | not-built | unconfirmed
confirmed() {
  local clean; clean=$(sed 's/\x1b\[[0-9;]*m//g' "$1")
  if echo "$clean" | grep -q 'without the `skia`'; then echo not-built; return; fi
  echo "$clean" | grep -qiE 'unrecognized renderer|falling back' && { echo unconfirmed; return; }
  echo "$clean" | grep -q "Renderer set explicitly.*backend=$2\( \|$\)" || { echo unconfirmed; return; }
  case "$2" in
    *software) echo ok ;;   # no rendering notifier on CPU renderers: the name is all there is
    *) echo "$clean" | grep -qE 'frame-bench: graphics_api=(NativeOpenGL|WGPU|Vulkan)' && echo ok || echo unconfirmed ;;
  esac
}
LOCKED=0
stop() {
  kill -TERM "$PID" 2>/dev/null
  local n=0
  while kill -0 "$PID" 2>/dev/null && [ $n -lt 10 ]; do sleep 0.5; n=$((n+1)); done
  kill -0 "$PID" 2>/dev/null && { echo "  shell did not exit within 5 s; killing it" >&2; kill -KILL "$PID" 2>/dev/null; }
  wait "$PID" 2>/dev/null; PID=""
}

printf '%-22s %9s %7s %7s %7s %9s %9s %9s\n' backend idle_cpu% rss_MB cpu_s frames median_ms p95_ms worst_ms
for b in "${BACKENDS[@]}"; do
  log=$(mktemp)
  # ---- idle pass: nothing driving it, no SLINT_DEBUG_PERFORMANCE ----
  if ! start "$b" "$log" YANTRIK_FRAME_BENCH=1; then
    printf '%-22s FAILED (see above)\n' "$b"; rm -f "$log"; continue
  fi
  case "$(confirmed "$log" "$b")" in
    ok) ;;
    *) st=$(confirmed "$log" "$b"); stop
       printf '%-22s %s\n' "$b" "$([ "$st" = not-built ] && echo 'not built (binary has no such renderer)' || echo 'unconfirmed (shell log does not name this backend)')"
       rm -f "$log"; continue ;;
  esac
  t0=$(ticks); sleep 10; t1=$(ticks)
  idle=$(awk -v a="$t0" -v b="$t1" -v hz="$HZ" 'BEGIN{printf "%.1f",(b-a)/hz/10*100}')
  rss=$(awk '/VmRSS/{printf "%.0f",$2/1024}' "/proc/$PID/status")
  stop
  # ---- frame pass: forced redraw, fixed 10 s of activity ----
  : >"$log"
  if ! start "$b" "$log" YANTRIK_FRAME_BENCH=1 SLINT_DEBUG_PERFORMANCE=refresh_full_speed,console; then
    printf '%-22s %9s %7s %7s %7s %9s %9s %9s\n' "$b" "$idle" "$rss" n/a n/a n/a n/a n/a; rm -f "$log"; continue
  fi
  lock=""; grep -q 'Starting locked' "$log" && { lock="*"; LOCKED=1; }
  kill -USR1 "$PID"   # open the measurement window: the frame bench clears its samples
  activity & ACT=$!
  c0=$(ticks); sleep 10; c1=$(ticks)
  kill "$ACT" 2>/dev/null; wait "$ACT" 2>/dev/null; ACT=""
  cpus=$(awk -v a="$c0" -v b="$c1" -v hz="$HZ" 'BEGIN{printf "%.1f",(b-a)/hz}')
  stop
  line=$(grep -o 'frame-bench: count.*' "$log" | tail -1)
  get() { echo "$line" | grep -o "$1=[0-9.]*" | cut -d= -f2; }
  frames=$(echo "$line" | grep -o 'count=[0-9]*' | cut -d= -f2)
  [ -z "$frames" ] && frames=$(grep -oiE '[0-9]+ frames' "$log" | tail -1 | grep -oE '[0-9]+')
  # The software renderers have no rendering notifier: a count of 0 there means "not measured".
  case "$b" in *software) frames="" ;; esac
  m=$(get median_ms); p=$(get p95_ms); w=$(get worst_ms)
  printf '%-22s %9s %7s %7s %7s %9s %9s %9s\n' "$b$lock" "$idle" "$rss" "$cpus" "${frames:-n/a}" "${m:-n/a}" "${p:-n/a}" "${w:-n/a}"
  rm -f "$log"
done
[ "$LOCKED" = 1 ] && echo "* FRAME PASS RAN ON THE LOCK SCREEN: the scratch shell started locked, so the activity had no desktop to act on."
locks_after=$(pgrep -cx yantrik-lock || true)
if [ "${locks_after:-0}" -gt "${locks_before:-0}" ]; then
  echo "!! SESSION LOCK CHANGED: yantrik-lock processes went from ${locks_before:-0} to ${locks_after:-0}; the session may be locked now." >&2
  exit 3
fi
