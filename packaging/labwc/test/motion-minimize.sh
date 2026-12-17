#!/bin/bash
# Exercise two real windows on a private headless pixman output. Run unprivileged
# with labwc, foot, wlrctl and wtype installed. No connection to a desktop.
set -euo pipefail
work=$(mktemp -d)
export HOME="$work" XDG_RUNTIME_DIR="$work/run" XDG_STATE_HOME="$work/state"
export XDG_CONFIG_HOME="$work/conf" WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1
export WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
mkdir -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
cat > "$XDG_CONFIG_HOME/rc.xml" <<'XML'
<labwc_config>
  <keyboard>
    <keybind key="F8"><action name="Iconify"/></keybind>
    <keybind key="F9"><action name="Close"/></keybind>
  </keyboard>
</labwc_config>
XML
log="$work/labwc.log"
stdbuf -oL -eL labwc -d -C "$XDG_CONFIG_HOME" > "$log" 2>&1 &
pid=$!
cleanup() {
    kill "$pid" 2>/dev/null || true
    wait "$pid" || true
    grep -a 'motion:' "$log" || true
    if [[ -s "$work/back.log" ]]; then tail -4 "$work/back.log"; fi
    if [[ -s "$work/front.log" ]]; then tail -4 "$work/front.log"; fi
    rm -rf -- "$work"
}
trap cleanup EXIT
for _ in {1..100}; do
    [[ -S "$XDG_RUNTIME_DIR/wayland-0" ]] && break
    sleep 0.05
done
export WAYLAND_DISPLAY=wayland-0
[[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]
for app in back front; do
    foot --app-id="$app" --window-size-pixels=1000x630 -T "$app" -e sleep 60 > "$work/$app.log" 2>&1 &
    for _ in {1..100}; do
        if wlrctl toplevel list | grep -q "^$app:"; then break; fi
        sleep 0.05
    done
    wlrctl toplevel list | grep -q "^$app:"
    sleep 0.6
done
# Prove that ordinary focus still moves. Let the governor's startup grace expire.
wlrctl toplevel focus app_id:back
sleep 0.6
wlrctl toplevel focus app_id:front
sleep 20
grep -q 'motion: kind=focus tier=plain' "$log"
for _ in 1 2 3; do
    wtype -k F8
    sleep 0.8
    wlrctl toplevel focus app_id:front
    sleep 0.8
done
wtype -k F9
sleep 0.6
# Compare both revisions with the same probe. Timing is reported, never a
# pass/fail threshold on a shared CPU. A completed close also proves liveness.
[[ $(grep -c 'motion: kind=minimize ' "$log") == 3 ]]
[[ $(grep -c 'motion: kind=restore ' "$log") == 3 ]]
grep -q 'motion: kind=close ' "$log"
if [[ ${1:-} != --baseline ]]; then
    [[ $(grep -c 'motion: focus already revealed by minimise' "$log") == 3 ]]
    [[ $(grep -c 'motion: kind=minimize .* capture_us=.* wait_ms=.* max_gap_ms=.* elapsed_ms=' "$log") == 3 ]]
fi
