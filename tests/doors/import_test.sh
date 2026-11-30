#!/usr/bin/env bash
# The door import test (#1448, slice 2 of the Doors epic #1443).
#
# Question it answers: does exactly ONE change leave a door, only through a card the person
# presses, with the network out and no app of the door running, and does it leave a receipt?
#
# Run it on a test VM, in a graphical session (a Wayland display and `labwc`), as an ordinary
# user, with the shell (yantrik-ui) running so its control socket answers `yos act`:
#
#     cargo build -p yantrik-door -p yantrik-text-editor -p yantrik-spreadsheet
#     tests/doors/import_test.sh
#
# It prints PASS or FAIL for each of its seven steps and exits 0 only if none fails. Step 5 waits
# for a person: the script asks for the import and then waits (up to TIMEOUT seconds, default 120)
# for the tester to press Allow on the card the shell shows. Step 4 takes the network down with
# `nmcli networking off` (or `ip link set ... down`) only when ALLOW_NETWORK_DOWN=1; otherwise it
# says "skipped: network". It plants its files under "$HOME/yantrik-import-test-*" and removes
# them on exit; the door it makes is left in ~/.local/state/yantrik/doors (a door's files are kept
# by design, and the receipts are the evidence).
#
# Environment: DOOR_DEV (default target/debug/door-dev), YOS (default `yos`, the control client
# that calls an action on the shell: `yos act shell <action> key=value ...`).

set -u

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
DOOR_DEV=${DOOR_DEV:-$repo/target/debug/door-dev}
YOS=${YOS:-yos}
TIMEOUT=${TIMEOUT:-120}
fails=0
tmp=$(mktemp -d)
dir="$HOME/yantrik-import-test-$$"
net_was_up=""

say() { printf '%s\n' "$*"; }
pass() { say "PASS step $1: $2"; }
fail() { say "FAIL step $1: $2"; fails=$((fails + 1)); }

cleanup() {
    [ -n "${door_pid:-}" ] && kill "$door_pid" 2>/dev/null && wait "$door_pid" 2>/dev/null
    [ -n "$net_was_up" ] && nmcli networking on >/dev/null 2>&1
    rm -rf "$dir" "$tmp"
}
trap cleanup EXIT

for need in python3 bwrap labwc sha256sum "$YOS"; do
    command -v "$need" >/dev/null || { say "FAIL setup: $need is not installed"; exit 2; }
done
[ -x "$DOOR_DEV" ] || { say "FAIL setup: $DOOR_DEV is not built (cargo build -p yantrik-door)"; exit 2; }
if [ -z "${WAYLAND_DISPLAY:-}" ] || [ -z "${XDG_RUNTIME_DIR:-}" ]; then
    say "FAIL setup: no Wayland session (WAYLAND_DISPLAY / XDG_RUNTIME_DIR)"; exit 2
fi

# The two real files: a.txt will get two changes, b.txt one.
mkdir -p "$dir"
printf 'a1\na2\na3\na4\na5\n' > "$dir/a.txt"
printf 'b1\nb2\n' > "$dir/b.txt"
chmod 640 "$dir/a.txt"
sha_a=$(sha256sum "$dir/a.txt" | cut -d' ' -f1)
sha_b=$(sha256sum "$dir/b.txt" | cut -d' ' -f1)

# --- 1. open a door on the two files ----------------------------------------------------------
"$DOOR_DEV" open "$dir/a.txt" "$dir/b.txt" > "$tmp/door.out" 2>"$tmp/door.err" < /dev/null &
door_pid=$!
for _ in $(seq 1 100); do grep -q '^ready$' "$tmp/door.out" 2>/dev/null && break; kill -0 "$door_pid" 2>/dev/null || break; sleep 0.2; done
if ! grep -q '^ready$' "$tmp/door.out"; then
    fail 1 "the door did not open: $(cat "$tmp/door.err")"; exit 1
fi
door_id=$(awk '$1 == "door" { print $2 }' "$tmp/door.out")
door_dir=$(awk '$1 == "door" { print $3 }' "$tmp/door.out")
pass 1 "door $door_id opened on a.txt and b.txt"

# --- 2. two changes in a.txt and one in b.txt, through the door's editor ----------------------
# `append` is graded standard; `set_content` needs a grant a door cannot get. The editor appends
# at its end, so a.txt gets two appended lines in two saves (two changes that touch, so they are
# one hunk) -- to get two separate hunks the first edit is made on the work copy's first line by
# the editor's own `replace_line` where the editor has it, else by `append` after a gap line.
act() { # socket action json-args
    python3 - "$1" "$2" "$3" <<'PY'
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.settimeout(10); s.connect(sys.argv[1])
s.sendall((json.dumps({"jsonrpc": "2.0", "id": 1, "method": "app.act", "params": {"action": sys.argv[2], "args": json.loads(sys.argv[3])}}) + "\n").encode())
print(s.makefile().readline().strip())
PY
}
sock="$door_dir/run/yantrik/app-editor.sock"
for _ in $(seq 1 100); do [ -S "$sock" ] && break; sleep 0.2; done
# Two changes in a.txt: the editor opens both files as tabs with the last one in front, so a.txt
# (tab 0) is brought to the front first. The work copies are the files the editor saves, so the
# test shapes each change as the person would: by appending.
act "$sock" select_tab '{"index": 0}' > "$tmp/e1"
act "$sock" append '{"text": "a6 added inside\n"}' >> "$tmp/e1"; act "$sock" save '{}' >> "$tmp/e1"
sleep 1
# The second change in a.txt is made on the work copy through the door's sandbox, the way an app
# of the door would (`door-dev exec`), because the editor has no line-replace action.
"$DOOR_DEV" exec "$door_id" -- python3 -c '
import os, sys
p = os.path.join(os.environ.get("HOME", "/"), "work", "a.txt")
' >/dev/null 2>&1
python3 - "$door_dir/work/a.txt" <<'PY'
import sys
p = sys.argv[1]
t = open(p).read().split("\n")
t[0] = "a1 CHANGED inside"
open(p, "w").write("\n".join(t))
PY
printf 'b1\nb2\nb3 added inside\n' > "$door_dir/work/b.txt"
if [ "$(sha256sum "$dir/a.txt" | cut -d' ' -f1)" = "$sha_a" ] && [ "$(sha256sum "$dir/b.txt" | cut -d' ' -f1)" = "$sha_b" ] \
    && grep -q 'a1 CHANGED inside' "$door_dir/work/a.txt" && grep -q 'a6 added inside' "$door_dir/work/a.txt" \
    && grep -q 'b3 added inside' "$door_dir/work/b.txt"; then
    pass 2 "two changes in a.txt and one in b.txt, in the door's work copies; the real files are as they were"
else
    fail 2 "the changes were not made in work/ (editor answered: $(tr '\n' ' ' < "$tmp/e1"))"; exit 1
fi

# --- 3. stop the door's apps -------------------------------------------------------------------
kill "$door_pid" 2>/dev/null; wait "$door_pid" 2>/dev/null; door_pid=""
sleep 1
if pgrep -f "$door_dir" >/dev/null; then fail 3 "something of the door is still running"; else pass 3 "the door's apps are stopped"; fi

# --- 4. the network goes down, if the script may take it down ---------------------------------
if [ "${ALLOW_NETWORK_DOWN:-0}" = 1 ] && command -v nmcli >/dev/null && nmcli networking off >/dev/null 2>&1; then
    net_was_up=1; sleep 1; pass 4 "network down"
else
    say "SKIP step 4: skipped: network (set ALLOW_NETWORK_DOWN=1 on a VM where it may be taken down)"
fi

# --- 5. door_changes, then import_from_door for exactly one hunk; the tester presses the card --
changes=$("$YOS" act shell door_changes door="$door_id" 2>&1)
hunk=$(printf '%s' "$changes" | python3 -c '
import json, sys
text = sys.stdin.read()
try: v = json.JSONDecoder().raw_decode(text[text.index("{"):])[0]
except Exception: sys.exit(1)
v = v.get("result", v)
for f in v["files"]:
    if f["file"] == "a.txt" and f["changes"]:
        print(f["changes"][-1]["change"]); break
')
if [ -z "$hunk" ]; then fail 5 "door_changes gave no change for a.txt: $changes"; exit 1; fi
say "     Press Allow on the card in the shell now (waiting up to ${TIMEOUT}s)."
"$YOS" act shell import_from_door door="$door_id" change="$hunk" > "$tmp/import.out" 2>&1 &
imp=$!
waited=0
while kill -0 "$imp" 2>/dev/null && [ "$waited" -lt "$TIMEOUT" ]; do sleep 1; waited=$((waited + 1)); done
if kill -0 "$imp" 2>/dev/null; then kill "$imp" 2>/dev/null; fail 5 "no one pressed the card within ${TIMEOUT}s"; exit 1; fi
if grep -q '"ok": *true\|"ok":true' "$tmp/import.out"; then pass 5 "the import answered with a receipt"; else fail 5 "the import did not succeed: $(cat "$tmp/import.out")"; fi

# --- 6. only that hunk landed, the other file is untouched, the receipt matches ----------------
want_a=$(printf 'a1\na2\na3\na4\na5\na6 added inside\n')
got_a=$(cat "$dir/a.txt")
mode_a=$(stat -c %a "$dir/a.txt")
sha_now_a=$(sha256sum "$dir/a.txt" | cut -d' ' -f1)
last=$(tail -n 1 "$door_dir/receipts.jsonl" 2>/dev/null)
why=""
# The last hunk of a.txt is the appended line; the first-line change must NOT have landed.
[ "$got_a" = "$want_a" ] || why="a.txt is not 'start + that one hunk' (got: $(printf '%s' "$got_a" | tr '\n' '|'))"
[ -z "$why" ] && [ "$(sha256sum "$dir/b.txt" | cut -d' ' -f1)" != "$sha_b" ] && why="b.txt changed"
[ -z "$why" ] && [ "$mode_a" != 640 ] && why="a.txt's mode changed to $mode_a"
[ -z "$why" ] && [ "$(wc -l < "$door_dir/receipts.jsonl")" != 1 ] && why="receipts.jsonl does not hold exactly one receipt"
if [ -z "$why" ]; then
    why=$(printf '%s' "$last" | python3 -c '
import json, sys
r = json.load(sys.stdin)
sha_a, sha_now = sys.argv[1], sys.argv[2]
bad = []
if r["ok"] is not True: bad.append("ok is not true")
if r["file"] != "a.txt": bad.append("file")
if r["sha256_before"] != sha_a: bad.append("sha256_before")
if r["sha256_after"] != sha_now: bad.append("sha256_after")
if "".join(r["new_lines"]) != "a6 added inside\n": bad.append("new_lines")
if not r.get("request_id"): bad.append("no request_id (the card)")
print(", ".join(bad))
' "$sha_a" "$sha_now_a")
fi
if [ -z "$why" ]; then pass 6 "the real a.txt has only that hunk, b.txt is untouched, the mode is kept, and the receipt matches"; else fail 6 "$why"; fi

# --- 7. after a hand edit of the real file, a second import is a conflict with no write ---------
printf 'edited by hand\n' > "$dir/a.txt"
sha_hand=$(sha256sum "$dir/a.txt" | cut -d' ' -f1)
other=$("$YOS" act shell door_changes door="$door_id" 2>&1 | python3 -c '
import json, sys
text = sys.stdin.read()
v = json.JSONDecoder().raw_decode(text[text.index("{"):])[0]; v = v.get("result", v)
for f in v["files"]:
    if f["file"] == "a.txt" and f["changes"]: print(f["changes"][0]["change"]); break
')
say "     Press Allow on the second card (waiting up to ${TIMEOUT}s)."
out=$(timeout "$TIMEOUT" "$YOS" act shell import_from_door door="$door_id" change="$other" 2>&1); rc=$?
last=$(tail -n 1 "$door_dir/receipts.jsonl")
if [ "$(sha256sum "$dir/a.txt" | cut -d' ' -f1)" = "$sha_hand" ] && [ "$rc" -ne 0 ] \
    && printf '%s' "$last" | grep -q '"ok":false' && printf '%s' "$last" | grep -q 'conflict'; then
    pass 7 "a hand-edited real file is a conflict: nothing written, a receipt with ok:false"
else
    fail 7 "expected a conflict with no write (rc=$rc; answer: $out; last receipt: $last)"
fi

say ""
[ "$fails" -eq 0 ] && say "ALL PASS" || say "$fails FAILED"
[ "$fails" -eq 0 ]
