#!/bin/bash
# Run as a normal user with the packaged labwc, grim, wlrctl and the title
# library. All clients use private sockets, including the outer compositor.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
title=${1:-/opt/yantrik/bin/libyantrik_mind_view_title.so}
[[ -r "$title" ]] || { echo "Pass the path of libyantrik_mind_view_title.so" >&2; exit 2; }
work=$(mktemp -d)
export HOME="$work" XDG_RUNTIME_DIR="$work/run" XDG_CONFIG_HOME="$work/conf"
export XDG_CACHE_HOME="$work/cache" XDG_STATE_HOME="$work/state"
export WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY
mkdir -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
outer=
inner=
cleanup() {
    if [[ $? -ne 0 ]]; then tail -n 12 "$work"/*.log || true; fi
    for pid in "$inner" "$outer"; do
        if [[ -n "$pid" ]]; then
            kill "$pid" 2>/dev/null || true
            wait "$pid" || true
        fi
    done
    rm -rf -- "$work"
}
trap cleanup EXIT
wait_socket() {
    for _ in {1..200}; do
        if [[ -S "$XDG_RUNTIME_DIR/$1" ]]; then return; fi
        sleep 0.05
    done
    echo "No $1 in the private session" >&2
    return 1
}
WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 labwc -C "$XDG_CONFIG_HOME" >"$work/outer.log" 2>&1 &
outer=$!
wait_socket wayland-0
export WAYLAND_DISPLAY=wayland-0
WLR_BACKENDS=wayland LD_PRELOAD="$title" YANTRIK_MIND_VIEW_TITLE="Mind View" \
    labwc -C "$root/config/labwc-mind" >"$work/inner.log" 2>&1 &
inner=$!
wait_socket wayland-1
mind() {
    timeout 3 wlrctl toplevel "$1" app_id:labwc "title:Mind View" "${@:2}"
}
wait_mind() {
    for _ in {1..100}; do
        if mind find "$@"; then return; fi
        sleep 0.05
    done
    return 1
}
frame() {
    WAYLAND_DISPLAY=wayland-1 timeout 3 grim -t ppm - >"$work/frame" || return 1
    [[ "$(head -c 2 "$work/frame")" == P6 ]]
}
wait_mind
frame
mind minimize
wait_mind state:minimized
# One last frame may still be in flight at minimize. A single read can
# therefore pass even when every subsequent capture hangs.
for n in 1 2 3; do
    frame || { echo "Hidden frame $n unavailable" >&2; exit 1; }
    mind find state:minimized
done
mind focus
wait_mind state:active
frame
echo "Mind View supplied all five frames and stayed minimized for all three hidden reads."
