#!/bin/bash
# Checks the pure decisions in yantrik-sleep-guard: which sessions it locks, which display it
# picks. Run: bash deploy/yantrik-os/yantrik-sleep-guard-selftest.sh
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=yantrik-sleep-guard
. "$HERE/yantrik-sleep-guard"
fails=0
is()  { if "$@"; then :; else echo "FAIL (should hold): $*"; fails=$((fails + 1)); fi; }
isnt() { if "$@"; then echo "FAIL (should not hold): $*"; fails=$((fails + 1)); fi; }
eq()  { [ "$1" = "$2" ] || { echo "FAIL: got '$1', wanted '$2'"; fails=$((fails + 1)); }; }

is   session_wanted wayland user yes no 1000
isnt session_wanted x11 user yes no 1000
isnt session_wanted wayland greeter yes no 1000
isnt session_wanted wayland user no no 1000
isnt session_wanted wayland user yes yes 1000
isnt session_wanted wayland user yes no 0
isnt session_wanted wayland user yes no ''
isnt session_wanted wayland user yes no '1000;rm'

is   display_ok wayland-0
is   display_ok wayland-12
isnt display_ok wayland-0.lock
isnt display_ok ../wayland-0
isnt display_ok 'wayland-0 x'
isnt display_ok ''

eq "$(pick_display wayland-1 wayland-0 wayland-1)" wayland-1
eq "$(pick_display '' wayland-0)" wayland-0
eq "$(pick_display wayland-9 wayland-0)" wayland-0
eq "$(pick_display ../x wayland-0)" wayland-0
isnt pick_display '' wayland-0 wayland-1
isnt pick_display '' 
eq "$(prop User $'Type=wayland\nUser=1000\nName=fresh')" 1000
eq "$(leader_display '1;x')" ""

[ "$fails" = 0 ] && echo "yantrik-sleep-guard selftest: ok" || { echo "$fails failed"; exit 1; }
