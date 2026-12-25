#!/bin/bash
# The voice key's down and up (#1952), as the startup client sees them. Run as a normal user
# with the packaged labwc, gcc, the Wayland and xkbcommon headers; optionally swaylock.
#
# Two compositors in a private session. The OUTER one is headless, and voice-keys.c types into it
# through the virtual-keyboard protocol, with real evdev codes and the us keymap (wtype makes its
# own keymap and codes, which a nested labwc reads with its own keymap and gets wrong). The INNER one runs as a window of the outer one
# (WLR_BACKENDS=wayland), and what the outer compositor delivers to that window arrives at the
# inner one as a keyboard of the wayland backend: a physical keyboard to the inner labwc, which
# is what labwc's push-to-talk requires. The probe is the inner labwc's startup client (-s).
# Typing at the INNER compositor directly (voice-keys there) is a virtual keyboard, and must do nothing.
#
# What this does not show: a keyboard device that libinput owns (there is no /dev/uinput in a
# build container), a VT switch (session inactive), and a keyboard unplugged mid-hold. Those
# are the unit tests of src/voice-key-core.c (t/voice-key.c), not this script.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
work=$(mktemp -d)
export HOME="$work" XDG_RUNTIME_DIR="$work/run" XDG_CONFIG_HOME="$work/conf"
export XDG_CACHE_HOME="$work/cache" XDG_STATE_HOME="$work/state"
export WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY
mkdir -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$work/inner"
log="$work/probe.log"
outer=
inner=
keeper=
cleanup() {
    status=$?
    if [[ $status -ne 0 ]]; then
        echo "--- probe"; cat "$log" 2>/dev/null || true
        echo "--- inner"; tail -n "${VOICE_KEY_DEBUG:+400}" "$work/inner.log" 2>/dev/null || true
        echo "--- outer"; tail -n 8 "$work/outer.log" 2>/dev/null || true
    fi
    for pid in "$keeper" "$inner" "$outer"; do
        if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
    done
    rm -rf -- "$work"
    exit $status
}
trap cleanup EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
wait_socket() {
    for _ in {1..200}; do
        [[ -S "$XDG_RUNTIME_DIR/$1" ]] && return
        sleep 0.05
    done
    fail "no $1 in the private session"
}

# The probe, built from the protocol file the shell uses
scanner=$(command -v wayland-scanner)
"$scanner" client-header "$root/packaging/labwc/yantrik-launch-origin-unstable-v1.xml" "$work/yantrik-launch-origin-unstable-v1-client-protocol.h"
"$scanner" private-code "$root/packaging/labwc/yantrik-launch-origin-unstable-v1.xml" "$work/origin-protocol.c"
gcc -Wall -Wextra -Wno-unused-parameter -Werror -I"$work" -o "$work/voice-probe" "$here/voice-probe.c" "$work/origin-protocol.c" \
    $(pkg-config --cflags --libs wayland-client)
# The keyboard that types: a virtual keyboard of the outer compositor
"$scanner" client-header "$here/virtual-keyboard-unstable-v1.xml" "$work/virtual-keyboard-unstable-v1-client-protocol.h"
"$scanner" private-code "$here/virtual-keyboard-unstable-v1.xml" "$work/vk-protocol.c"
gcc -Wall -Wextra -Wno-unused-parameter -Werror -I"$work" -o "$work/voice-keys" "$here/voice-keys.c" "$work/vk-protocol.c"     $(pkg-config --cflags --libs wayland-client xkbcommon)

# Outer compositor: no bindings of its own, a headless output
cat > "$XDG_CONFIG_HOME/rc.xml" <<'XML'
<?xml version="1.0"?>
<labwc_config>
  <keyboard><default /></keyboard>
</labwc_config>
XML
WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 labwc ${VOICE_KEY_DEBUG:+-d} -C "$XDG_CONFIG_HOME" >"$work/outer.log" 2>&1 &
outer=$!
wait_socket wayland-0
outer_display=wayland-0
# A keyboard that stays for the whole run: the outer seat has one from the start, so the inner
# window is given the keyboard focus when it opens
WAYLAND_DISPLAY=$outer_display "$work/voice-keys" sleep 3600000 &
keeper=$!
sleep 0.5

# Inner compositor: the shipped rc.xml, so the voice binding is the one the OS has.
start_inner() {
    : > "$log"
    rm -f "$XDG_RUNTIME_DIR"/wayland-1*
    WAYLAND_DISPLAY=$outer_display WLR_BACKENDS=wayland VOICE_PROBE_LOG="$log" VOICE_PROBE_VERSION=$1 \
        labwc ${VOICE_KEY_DEBUG:+-d} -C "$work/inner" -s "$work/voice-probe" >"$work/inner.log" 2>&1 &
    inner=$!
    wait_socket wayland-1
    for _ in {1..100}; do grep -q '^bound' "$log" && break; sleep 0.05; done
    grep -q "^bound v$1" "$log" || fail "the probe did not bind version $1"
    # the inner window takes the outer keyboard focus
    sleep 0.5
}
cp "$root/config/labwc/rc.xml" "$work/inner/rc.xml"

# The cases below are written as wtype is: -M/-P press, -m/-p release (a modifier or a key), -s MS wait
to_keys() {
    while (( $# )); do
        case $1 in
            -M|-P) echo down "$2" ;;
            -m|-p) echo up "$2" ;;
            -s) echo sleep "$2" ;;
            *) fail "to_keys: $1" ;;
        esac
        shift 2
    done
}
type_outer() { WAYLAND_DISPLAY=$outer_display "$work/voice-keys" $(to_keys "$@"); }
type_inner() { WAYLAND_DISPLAY=wayland-1 "$work/voice-keys" $(to_keys "$@"); }
events() { sed -n "$((mark + 1)),\$p" "$log" | grep -v '^bound' || true; }
mark_now() { mark=$(wc -l < "$log"); }
ms_of() { echo "$1" | awk '{print $2}'; }
count() { events | grep -c "^$1 " || true; }

# After a case: exactly the events given, in order (names only), and the up never before the down
expect_names() {
    local want="$1" got
    got=$(events | awk '{print $1}' | tr '\n' ' ' | sed 's/ $//')
    if [[ -n "${VOICE_KEY_VERBOSE:-}" ]]; then events | sed 's/^/    /'; fi
    [[ "$got" == "$want" ]] || fail "$case_name: wanted '$want', got '$got' ($(events | tr '\n' ';'))"
}
# held time between the first down and the first up, in ms
held_ms() {
    local d u
    d=$(ms_of "$(events | grep -m1 '^voice_down')")
    u=$(ms_of "$(events | grep -m1 '^voice_up')")
    echo $(( (u - d) & 0xffffffff ))
}
case_start() { case_name=$1; mark_now; echo "case: $1"; }

start_inner 3

case_start "a press let go at once"
type_outer -M logo -M shift -P space -s 150 -p space -m shift -m logo
sleep 0.4
expect_names "voice_down voice_up"
h=$(held_ms); (( h >= 100 && h < 400 )) || fail "$case_name: held $h ms"

case_start "held 1.8 s, past the key repeat delay: still one down and one up"
type_outer -M logo -M shift -P space -s 1800 -p space -m shift -m logo
sleep 0.4
expect_names "voice_down voice_up"
h=$(held_ms); (( h >= 1600 && h < 2400 )) || fail "$case_name: held $h ms"

case_start "Super let go first: the up comes then, not at the space"
type_outer -M logo -M shift -P space -s 400 -m logo -s 700 -p space -m shift
sleep 0.4
expect_names "voice_down voice_up"
h=$(held_ms); (( h >= 300 && h < 800 )) || fail "$case_name: the up came after $h ms, not at the modifier"

case_start "Shift let go first"
type_outer -M logo -M shift -P space -s 400 -m shift -s 700 -p space -m logo
sleep 0.4
expect_names "voice_down voice_up"
h=$(held_ms); (( h >= 300 && h < 800 )) || fail "$case_name: the up came after $h ms, not at the modifier"

case_start "another key pressed on top: the hold goes on"
type_outer -M logo -M shift -P space -s 300 -M ctrl -s 300 -m ctrl -s 300 -p space -m shift -m logo
sleep 0.4
expect_names "voice_down voice_up"
h=$(held_ms); (( h >= 800 )) || fail "$case_name: ended after $h ms"

case_start "a different combination does nothing"
type_outer -M logo -P space -s 150 -p space -m logo
type_outer -M shift -P space -s 150 -p space -m shift
sleep 0.3
expect_names ""

case_start "a virtual keyboard on the inner compositor itself sends nothing"
type_inner -M logo -M shift -P space -s 300 -p space -m shift -m logo
sleep 0.4
expect_names ""

case_start "labwc reconfigured while held: the up comes at once, and no second down"
type_outer -M logo -M shift -P space -s 2200 -p space -m shift -m logo &
typer=$!
sleep 0.9
kill -HUP "$inner"
wait "$typer"
sleep 0.4
expect_names "voice_down voice_up"
h=$(held_ms); (( h >= 400 && h < 1700 )) || fail "$case_name: the up came after $h ms"

case_start "again after the reconfigure: a new hold is a new down and up"
type_outer -M logo -M shift -P space -s 200 -p space -m shift -m logo
sleep 0.4
expect_names "voice_down voice_up"

if command -v swaylock >/dev/null; then
    case_start "session locked while held: the up comes at the lock, and nothing under it"
    type_outer -M logo -M shift -P space -s 2500 -p space -m shift -m logo &
    typer=$!
    sleep 0.8
    WAYLAND_DISPLAY=wayland-1 swaylock -f -c 000000 >"$work/swaylock.log" 2>&1 || fail "swaylock did not lock"
    wait "$typer"
    sleep 0.4
    expect_names "voice_down voice_up"
    h=$(held_ms); (( h < 1700 )) || fail "$case_name: the up came after $h ms"
    mark_now
    type_outer -M logo -M shift -P space -s 200 -p space -m shift -m logo
    sleep 0.3
    expect_names ""
    pkill -USR1 -x swaylock || true
    sleep 0.5
    case_start "unlocked: the key works again"
    type_outer -M logo -M shift -P space -s 200 -p space -m shift -m logo
    sleep 0.4
    expect_names "voice_down voice_up"
else
    echo "skipped: lock while held (swaylock is not installed)"
fi

case_start "labwc shut down while held: the up is sent before the connection closes"
type_outer -M logo -M shift -P space -s 2500 -p space -m shift -m logo &
typer=$!
sleep 0.9
kill -TERM "$inner"
ended=0
wait "$inner" 2>/dev/null || ended=$?
inner=
wait "$typer" || true
sleep 0.2
(( ended == 0 )) || fail "$case_name: labwc ended with $ended"
expect_names "voice_down voice_up closed"

echo "case: a shell that bound version 2 still gets the one event, and no down or up"
start_inner 2
case_start "version 2: a press"
type_outer -M logo -M shift -P space -s 200 -p space -m shift -m logo
sleep 0.4
(( $(count voice) >= 1 )) || fail "$case_name: no voice event ($(events | tr '\n' ';'))"
(( $(count voice_down) == 0 && $(count voice_up) == 0 )) || fail "$case_name: a version 2 client got a down or up"

echo "PASS"
