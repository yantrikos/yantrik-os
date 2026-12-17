#!/bin/bash
# Run unprivileged with patched labwc, foot, wtype and wlrctl. Uses only
# its own headless compositor. The startup foot stands in for the shell.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
work=$(mktemp -d)
export HOME="$work" XDG_RUNTIME_DIR="$work/run" XDG_STATE_HOME="$work/state"
export XDG_CONFIG_HOME="$work/conf" WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1
export WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
mkdir -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
# Use the shipping shortcut. F8 exercises the menu's bare Iconify path.
{
    echo '<labwc_config><keyboard>'
    sed -n '/<keybind key="W-Down">/,/<\/keybind>/p' "$root/config/labwc/rc.xml"
    echo '<keybind key="F8"><action name="Iconify" /></keybind>'
    echo '</keyboard></labwc_config>'
} > "$XDG_CONFIG_HOME/rc.xml"
grep -q 'query canIconify="yes"' "$XDG_CONFIG_HOME/rc.xml"
cat > "$work/start" <<'SH'
#!/bin/sh
exec foot --app-id=shell-probe -T "Yantrik OS" -e sleep 90
SH
chmod +x "$work/start"
log="$work/labwc.log"
labwc -d -C "$XDG_CONFIG_HOME" -s "$work/start" > "$log" 2>&1 &
pid=$!
cleanup() {
    if [[ $? != 0 ]]; then tail -40 "$log"; fi
    kill "$pid" 2>/dev/null || true
    wait "$pid" || true
    rm -rf -- "$work"
}
trap cleanup EXIT
export WAYLAND_DISPLAY=wayland-0
for _ in {1..150}; do
    if [[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]; then break; fi
    sleep 0.05
done
[[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]
wait_for() {
    for _ in {1..80}; do
        if wlrctl toplevel find "$@"; then return; fi
        sleep 0.05
    done
    echo "Failed to find $*" >&2
    return 1
}
refused() {
    local before
    before=$(grep -ac 'shell: refused minimize' "$log" || true)
    "$@"
    for _ in {1..60}; do
        if (( $(grep -ac 'shell: refused minimize' "$log" || true) > before )); then
            wait_for app_id:shell-probe state:active
            return
        fi
        sleep 0.05
    done
    echo "No refusal for $*" >&2
    return 1
}
wait_for app_id:shell-probe "title:Yantrik OS" state:active
refused wtype -M logo -k Down -m logo
refused wtype -k F8
refused wlrctl toplevel minimize "title:Yantrik OS"

# A second client with exactly the same title must still minimize.
foot --app-id=ordinary-probe -T "Yantrik OS" -e sleep 60 >> "$log" 2>&1 &
wait_for app_id:ordinary-probe "title:Yantrik OS" state:active
wtype -M logo -k Down -m logo
wait_for app_id:ordinary-probe state:minimized
wait_for app_id:shell-probe state:active
# The reported sequence, immediately after minimizing the last app.
refused wtype -M logo -k Down -m logo
wlrctl toplevel focus app_id:ordinary-probe
wait_for app_id:ordinary-probe state:active
wlrctl toplevel minimize app_id:ordinary-probe
wait_for app_id:ordinary-probe state:minimized
wait_for app_id:shell-probe state:active
echo "PASS: startup desktop stayed visible, same-title app minimized and restored"
