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

# A process that ends during the scan (a status symlink that points nowhere: the glob matches it,
# the read fails) must not put text in the answer, and must not make the scan fail.
T="$(mktemp -d)"
PROC_ROOT="$T/proc"; RUN_DIR="$T/run"
mkdir -p "$PROC_ROOT"/{100,101,102,103}
printf 'Name:\tlabwc\nPPid:\t50\nUid:\t1000\t1000\t1000\t1000\n' >"$PROC_ROOT/100/status"
printf 'Name:\tlabwc\nPPid:\t77\nUid:\t1000\t1000\t1000\t1000\n' >"$PROC_ROOT/101/status"
printf 'Name:\tbash\nPPid:\t50\nUid:\t1000\t1000\t1000\t1000\n' >"$PROC_ROOT/102/status"
ln -s /nonexistent/status "$PROC_ROOT/103/status"
eq "$(compositor_pid 50 1000 2>/dev/null)" 100
eq "$(compositor_pid 50 1000 2>&1 >/dev/null)" ""
eq "$(compositor_pid 50 1001 2>/dev/null || echo none)" none
eq "$(compositor_pid '1;x' 1000 2>/dev/null || echo none)" none
printf 'Name:\tlabwc\nPPid:\t50\nUid:\t1000\t1000\t1000\t1000\n' >"$PROC_ROOT/101/status"
eq "$(compositor_pid 50 1000 2>/dev/null || echo none)" none   # two: ambiguous, no guess

# What a client that did not return 0 means.
eq "$(classify_start 0 success 0 no)" locked
eq "$(classify_start 1 exit-code 4 yes)" locked                                  # held note: locked, whatever else
eq "$(classify_start 1 timeout 0 yes)" locked
eq "$(classify_start 1 exit-code 3 no)" $'unlocked\tthe compositor has no session lock'
eq "$(classify_start 1 exit-code 4 no)" $'unlocked\tthe lock screen could not take the lock'
eq "$(classify_start 1 timeout 0 no | cut -f1)" unconfirmed                      # cut off: not known
eq "$(classify_start 1 protocol 0 no | cut -f1)" unconfirmed
eq "$(classify_start 1 signal 15 no | cut -f1)" unconfirmed
eq "$(classify_start 1 '' '' no | cut -f1)" unconfirmed                          # unreadable: not known
eq "$(classify_start 1 exit-code 1 no | cut -f1)" unconfirmed                    # an exit we do not know

# The note: held, anything else, a link, no file. (The selftest reads it as itself: the real
# read_as_user drops to the session user with setpriv.)
read_as_user() { head -c 16 -- "$2" 2>/dev/null; }
RUNTIME_ROOT="$T/user"; mkdir -p "$RUNTIME_ROOT/1000"
printf 'held\n' >"$RUNTIME_ROOT/1000/$NOTE"
is held_note 1000
printf 'unlocked' >"$RUNTIME_ROOT/1000/$NOTE"; isnt held_note 1000
rm -f -- "${RUNTIME_ROOT:?}/1000/$NOTE"
rm -f -- "${RUNTIME_ROOT:?}/1000/$NOTE"; isnt held_note 1000

# A failure writes the record the shell shows: <epoch><TAB><kind><TAB><why>, per uid.
record_failure 1000 unlocked "no compositor was found for the session"
rec="$(cat "$RUN_DIR/sleep-guard-1000.failed")"
eq "${rec#*$'\t'}" $'unlocked\tno compositor was found for the session'
case "${rec%%$'\t'*}" in *[!0-9]* | '') echo "FAIL: epoch is not a number: $rec"; fails=$((fails + 1)) ;; esac
record_failure '1000/../x' unlocked "no"
record_failure 1000 locked "a kind that is not a failure"
[ "$(ls "$RUN_DIR" | wc -l)" = 1 ] && grep -q "unlocked" "$RUN_DIR/sleep-guard-1000.failed" || { echo "FAIL: a bad uid or kind wrote or changed a file"; fails=$((fails + 1)); }
# fail_session logs and records in one step; a successful --after records nothing.
rm -f -- "${RUN_DIR:?}"/*; fail_session 3 1001 unlocked "the lock screen program is missing" >/dev/null
grep -q $'\tunlocked\t' "$RUN_DIR/sleep-guard-1001.failed" || { echo "FAIL: fail_session left no record"; fails=$((fails + 1)); }
rm -f -- "${RUN_DIR:?}"/*; after success; [ -z "$(ls "$RUN_DIR" 2>/dev/null)" ] || { echo "FAIL: success recorded a failure"; fails=$((fails + 1)); }
rm -rf "$T"

[ "$fails" = 0 ] && echo "yantrik-sleep-guard selftest: ok" || { echo "$fails failed"; exit 1; }
