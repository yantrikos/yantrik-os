#!/bin/bash
# Exercise the packaged compositor with standalone clients in a private session.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
work=$(mktemp -d)
export HOME="$work" XDG_RUNTIME_DIR="$work" XDG_CONFIG_HOME="$work"
export XDG_STATE_HOME="$work" WLR_BACKENDS=headless WLR_RENDERER=pixman
export WLR_HEADLESS_OUTPUTS=1 WLR_LIBINPUT_NO_DEVICES=1
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
{
    echo '<labwc_config>'
    grep '^  <margin ' "$root/config/labwc/rc.xml"
    echo '</labwc_config>'
} > "$work/rc.xml"
log="$work/lab.log"
labwc -d -C "$work" > "$log" 2>&1 &
pid=$!
cleanup() {
    if [[ $? != 0 ]]; then tail -35 "$log"; fi
    kill "$pid" 2>/dev/null || true
    wait "$pid" || true
    rm -rf -- "$work"
}
trap cleanup EXIT
export WAYLAND_DISPLAY=wayland-0
for _ in {1..100}; do
    [[ -S "$work/$WAYLAND_DISPLAY" ]] && break
    sleep .05
done
for mode in 1280x800 1920x1080; do
    wlr-randr --output HEADLESS-1 --custom-mode "$mode"
    for i in 1 2 3 4; do
        size=1120x760
        if [[ $i == 2 ]]; then size=800x500; fi
        foot --app-id="yantrik-probe$i" -o "initial-window-size-pixels=$size" -T "test$i" -e sleep 45 >> "$work/client.log" 2>&1 &
        for _ in {1..100}; do
            wlrctl toplevel find "app_id:yantrik-probe$i" state:active && break
            sleep .05
        done
        wlrctl toplevel find "app_id:yantrik-probe$i" state:active
    done
    wlrctl toplevel focus app_id:yantrik-probe1
    sleep .2
    wlrctl toplevel find app_id:yantrik-probe1 state:active
    for i in 1 2 3 4; do wlrctl toplevel close "app_id:yantrik-probe$i"; done
    sleep .3
done
python3 - "$log" <<'PY'
import re, sys
log = open(sys.argv[1], errors="replace").read()
boxes = [tuple(map(int, b)) for b in re.findall(r"initial app placement (\d+)x(\d+) at (\d+),(\d+)", log)]
assert len(boxes) == 8, boxes
for w, h, group in [(1280, 800, boxes[:4]), (1920, 1080, boxes[4:])]:
    print(w, h, group)
    for i, (width, height, x, y) in enumerate(group):
        assert 0 <= x and x + width <= w and 36 <= y and y + height <= h - 64
        assert width <= w * 78 // 100 and height <= (h - 100) * 82 // 100
        if i:
            assert x > group[i - 1][2] and y > group[i - 1][3]
    assert group[1][0] < group[0][0] and group[1][1] < group[0][1]
PY
