#!/bin/bash
# After a window has come up with its animation, the frame labwc draws has its corners, title and buttons. Run unprivileged
# with labwc, foot, wlrctl, grim and python3 installed, on a private headless pixman output. No connection to a desktop.
set -euo pipefail
work=$(mktemp -d)
export HOME="$work" XDG_RUNTIME_DIR="$work/run" XDG_STATE_HOME="$work/state" XDG_CONFIG_HOME="$work/conf"
export WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
mkdir -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
printf '<labwc_config><theme><cornerRadius>10</cornerRadius></theme></labwc_config>\n' > "$XDG_CONFIG_HOME/rc.xml"
stdbuf -oL -eL labwc -d -C "$XDG_CONFIG_HOME" > "$work/labwc.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" || true; rm -rf -- "$work"' EXIT
for _ in {1..100}; do [[ -S "$XDG_RUNTIME_DIR/wayland-0" ]] && break; sleep 0.05; done
export WAYLAND_DISPLAY=wayland-0
foot --app-id=framed --window-size-pixels=600x300 -T "A title to read" -e sleep 30 > "$work/foot.log" 2>&1 &
for _ in {1..100}; do wlrctl toplevel list | grep -q '^framed:' && break; sleep 0.05; done
sleep 1.5
grep -q "motion: kind=open tier=[a-z]* frames=[1-9]" "$work/labwc.log" || { echo "the window came up without its animation: nothing was tested" >&2; exit 1; }
grim -t ppm "$work/shot.ppm"
python3 - "$work/shot.ppm" <<'PY'
import sys
data = open(sys.argv[1], "rb").read()
magic, size, top, pixels = data.split(b"\n", 3)
w, h = map(int, size.split())
at = lambda x, y: pixels[(y * w + x) * 3:(y * w + x) * 3 + 3]
desk = at(2, 2)
# The window's rows; the pointer is on the picture too, and is no window.
rows = [y for y in range(h) if sum(at(x, y) != desk for x in range(w)) > 300]
if not rows:
    sys.exit("no window on the picture")
top = rows[0]
bar = [at(x, y) for y in range(top + 3, top + 20) for x in range(w) if at(x, y) != desk]
shades = len(set(bar))
left = lambda y: next(x for x in range(w) if at(x, y) != desk)
# Text, buttons and round corners have many shades; a bare bar is one colour, shorter than the window under it.
print(f"title bar: {shades} shades, starts at {left(top + 18)}, the window under it at {left(rows[-1] - 5)}")
sys.exit(0 if shades > 8 and abs(left(top + 18) - left(rows[-1] - 5)) <= 1 else 1)
PY
echo "the title bar is whole"
