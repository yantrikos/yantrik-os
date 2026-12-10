#!/bin/bash
# Checks the pure decisions in yantrik-sleep-guard: which sessions it locks, which compositor and
# display it picks. Run: bash deploy/yantrik-os/yantrik-sleep-guard-selftest.sh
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

# The compositor is the labwc that is a direct child of the leader, owned by the session user.
is   is_compositor labwc 500 1000 500 1000
isnt is_compositor labwc 777 1000 500 1000   # the nested one: a child of the shell
isnt is_compositor labwc 500 1001 500 1000   # another user's
isnt is_compositor yantrik-shell 500 1000 500 1000

# Two sockets in the directory, the leader's labwc holds wayland-0 (inode 100); the nested labwc's
# wayland-1 (inode 200) and one a user planted as wayland-5 (inode 300) change nothing.
TABLE='Num       RefCount Protocol Flags    Type St Inode Path
0000000000000000: 00000002 00000000 00010000 0001 01 100 /run/user/1000/wayland-0
0000000000000000: 00000002 00000000 00010000 0001 01 200 /run/user/1000/wayland-1
0000000000000000: 00000002 00000000 00010000 0001 01 300 /run/user/1000/wayland-5
0000000000000000: 00000003 00000000 00000000 0001 03 101
0000000000000000: 00000002 00000000 00010000 0001 01 400 /tmp/wayland-0'
eq "$(display_from_table /run/user/1000 '100 101' <<<"$TABLE")" wayland-0
eq "$(display_from_table /run/user/1000 '100 101 300' <<<"$TABLE" || echo none)" none  # two of its own: ambiguous, so none
eq "$(display_from_table /run/user/1000 '999' <<<"$TABLE" || echo none)" none
eq "$(display_from_table /run/user/1000 '400' <<<"$TABLE" || echo none)" none  # not under the runtime dir
eq "$(display_from_table /run/user/1000 '101' <<<"$TABLE" || echo none)" none  # connected, not listening
eq "$(prop User $'Type=wayland\nUser=1000\nName=fresh')" 1000

[ "$fails" = 0 ] && echo "yantrik-sleep-guard selftest: ok" || { echo "$fails failed"; exit 1; }
