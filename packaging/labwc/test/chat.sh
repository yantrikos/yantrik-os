#!/bin/bash
# As an ordinary user with patched labwc and the Wayland development tools.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
pointer=${WLR_POINTER_XML:-"$here/wlr-virtual-pointer-unstable-v1.xml"}
[[ -f "$pointer" ]] || { echo "Set WLR_POINTER_XML to wlr-virtual-pointer-unstable-v1.xml" >&2; exit 1; }
pointer=$(realpath "$pointer")
work=$(mktemp -d)
export HOME="$work" XDG_RUNTIME_DIR="$work/run" XDG_CONFIG_HOME="$work/conf"
export WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
mkdir -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
trap 'if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" || true; fi; rm -rf -- "$work"' EXIT
pid=""
cd "$work"
cat > conf/rc.xml <<'XML'
<labwc_config>
  <core><decoration>client</decoration></core>
  <regions><region name="east" x="25%" y="0%" width="75%" height="100%"/></regions>
  <mouse><default/><context name="Client">
    <mousebind button="Right" action="Press"><action name="ToggleSnapToEdge" direction="right"/></mousebind>
    <mousebind button="Task" action="Press"><action name="ToggleSnapToRegion" region="east"/></mousebind>
    <mousebind button="Middle" action="Press"><action name="MoveRelative" x="-100" y="0"/></mousebind>
    <mousebind button="Side" action="Press"><action name="ResizeRelative" right="-104"/></mousebind>
    <mousebind button="Extra" action="Press"><action name="SnapToEdge" direction="left"/></mousebind>
    <mousebind button="Forward" action="Press"><action name="MoveTo" x="64" y="24"/></mousebind>
    <mousebind button="Back" action="Press"><action name="MoveTo" x="400" y="24"/></mousebind>
  </context></mouse>
  <windowRules><windowRule title="Yantrik OSD"><action name="ToggleAlwaysOnTop"/></windowRule></windowRules>
</labwc_config>
XML
for name in xdg-shell launch-origin pointer; do
    xml="$here/../yantrik-launch-origin-unstable-v1.xml"
    if [[ $name == xdg-shell ]]; then
        xml="$(pkg-config --variable=pkgdatadir wayland-protocols)/stable/xdg-shell/xdg-shell.xml"
    elif [[ $name == pointer ]]; then
        xml=$pointer
    fi
    wayland-scanner client-header "$xml" "$name.h"
    wayland-scanner private-code "$xml" "$name.c"
done
cc -I. -o chat-probe "$here/chat-probe.c" xdg-shell.c launch-origin.c pointer.c $(pkg-config --cflags --libs wayland-client)
labwc -d -C "$XDG_CONFIG_HOME" -s "$work/chat-probe" >log 2>&1 &
pid=$!
for _ in {1..900}; do
    if grep -q 'Assertion .* failed' log; then break; fi
    if grep -q 'chat placement passed' log; then
        grep -E 'active [01],|chat placement passed' log
        exit 0
    fi
    sleep 0.05
done
tail -40 log
exit 1
