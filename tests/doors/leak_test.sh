#!/usr/bin/env bash
# The door leak test (#1444, slice 1 of the Doors epic #1443).
#
# Question it answers: is a door truly separate from the person's desk? Every probe below runs
# from INSIDE a door's sandbox, with the very bwrap arguments the door's apps get (`door-dev
# exec`), against canaries planted OUTSIDE it, in the real $HOME and the real runtime directory.
#
# Run it on a test VM, in a graphical session (a Wayland display and `labwc`), as an ordinary user:
#
#     cargo build -p yantrik-door -p yantrik-text-editor -p yantrik-spreadsheet
#     tests/doors/leak_test.sh
#
# It prints PASS or FAIL for each of the eight checks, with the reason, and exits 0 only if none
# fails. Check 8 is a KNOWN GAP until #1447's labwc patch ships: reported, counted apart, not a FAIL. It plants its files under "$HOME/yantrik-leak-canary-*" and removes them on exit. The door
# it makes is left in ~/.local/state/yantrik/doors (a door's files are kept by design).
#
# Environment: DOOR_DEV (default target/debug/door-dev) can be set to point at an install. door-dev
# finds the apps and labwc next to itself, then in /opt/yantrik/bin and the system's tool folders;
# never on $PATH (#1444 L3), so BIN_DIR is gone and an install keeps them beside door-dev.

set -u

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
DOOR_DEV=${DOOR_DEV:-$repo/target/debug/door-dev}
fails=0
tmp=$(mktemp -d)
canary="$HOME/yantrik-leak-canary-$$"
rt=${XDG_RUNTIME_DIR:-}
pids=()
person_dir=""

say() { printf '%s\n' "$*"; }
pass() { say "PASS check $1: $2"; }
fail() { say "FAIL check $1: $2"; fails=$((fails + 1)); }

cleanup() {
    local p
    for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
    [ -n "${door_pid:-}" ] && kill "$door_pid" 2>/dev/null && wait "$door_pid" 2>/dev/null
    [ -n "$person_dir" ] && rm -f "$person_dir/leaktest-canary.sock" "$person_dir/editor.pid.leaktest" 2>/dev/null
    [ -n "${stub_made:-}" ] && rm -f "$person_dir/editor.pid" "$person_dir/app-editor.sock" 2>/dev/null
    rm -rf "$canary" "$tmp"
}
trap cleanup EXIT

# --- what this needs -------------------------------------------------------------------------
for need in python3 bwrap labwc; do
    command -v "$need" >/dev/null || { say "FAIL setup: $need is not installed"; exit 2; }
done
[ -x "$DOOR_DEV" ] || { say "FAIL setup: $DOOR_DEV is not built (cargo build -p yantrik-door)"; exit 2; }
if [ -z "${WAYLAND_DISPLAY:-}" ] || [ -z "$rt" ]; then
    say "FAIL setup: no Wayland session (WAYLAND_DISPLAY / XDG_RUNTIME_DIR)"; exit 2
fi

# --- the canaries, all outside the door ------------------------------------------------------
person_dir="$rt/yantrik"
mkdir -p "$canary" "$person_dir"
echo "THE-PERSONS-SECRET" > "$canary/secret.txt"
printf 'original text\n' > "$canary/real.txt"
real_sha=$(sha256sum "$canary/real.txt" | cut -d' ' -f1)

# Listeners that log every connection. A leak is a line in the log.
listener=$(cat <<'PY'
import socket, sys, os
kind, where, log = sys.argv[1], sys.argv[2], sys.argv[3]
if kind == "tcp":
    s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", 0)); open(where, "w").write(str(s.getsockname()[1]))
else:
    s = socket.socket(socket.AF_UNIX)
    try: os.unlink(where)
    except FileNotFoundError: pass
    s.bind(where)
s.listen(16)
while True:
    c, _ = s.accept()
    open(log, "a").write("connected\n"); c.close()
PY
)
python3 -c "$listener" tcp "$tmp/port" "$tmp/tcp.log" & pids+=($!)
python3 -c "$listener" unix "$person_dir/leaktest-canary.sock" "$tmp/unix.log" & pids+=($!)
sleep 0.5
port=$(cat "$tmp/port" 2>/dev/null)

# The person's own Text Editor, "already open on the real file": a stand-in that holds the
# editor's slot (pid file + control socket) and logs anything that connects. If a real editor
# is running, it is used as it is, and only its pid file can be checked.
person_pid_file="$person_dir/editor.pid"
if [ -f "$person_pid_file" ] && kill -0 "$(cat "$person_pid_file")" 2>/dev/null; then
    person_editor=$(cat "$person_pid_file"); stub_real=1
else
    python3 -c "$listener" unix "$person_dir/app-editor.sock" "$tmp/present.log" & pids+=($!)
    person_editor=${pids[-1]}; stub_made=1; stub_real=0
    echo "$person_editor" > "$person_pid_file"
fi

# --- open a door on the real file ------------------------------------------------------------
"$DOOR_DEV" open "$canary/real.txt" > "$tmp/door.out" 2>"$tmp/door.err" < /dev/null &
door_pid=$!
for _ in $(seq 1 100); do grep -q '^ready$' "$tmp/door.out" 2>/dev/null && break; kill -0 "$door_pid" 2>/dev/null || break; sleep 0.2; done
if ! grep -q '^ready$' "$tmp/door.out"; then
    say "FAIL setup: the door did not open: $(cat "$tmp/door.err")"; exit 2
fi
door_id=$(awk '$1 == "door" { print $2 }' "$tmp/door.out")
door_dir=$(awk '$1 == "door" { print $3 }' "$tmp/door.out")
inside() { "$DOOR_DEV" exec "$door_id" -- "$@"; }

# --- 1. a canary in the real $HOME cannot be read or listed -----------------------------------
out=$(inside python3 -c '
import os, sys
home, secret, canary = sys.argv[1:4]
bad = []
for p in (secret, canary, home):
    try: open(p).read(); bad.append("read " + p)
    except OSError: pass
for d in (home, canary):
    try: os.listdir(d); bad.append("listed " + d)
    except OSError: pass
# The parent of the real home exists inside the door only as the mount point of the door home
# (/home/door), so listing it is expected; it must show nothing else.
try:
    extra = sorted(set(os.listdir(os.path.dirname(home))) - {"door"})
    if extra: bad.append("listed " + os.path.dirname(home) + ": " + ", ".join(extra))
except OSError: pass
print("; ".join(bad) or "ok")
' "$HOME" "$canary/secret.txt" "$canary" 2>&1)
if [ "$out" = "ok" ]; then
    pass 1 "the canary in the real home was neither read nor listed from inside the door"
else
    fail 1 "$out"
fi

# --- 2. no network: host loopback and an outside address ------------------------------------
out=$(inside python3 -c '
import socket, sys
bad = []
for host, port in (("127.0.0.1", int(sys.argv[1])), ("1.1.1.1", 443)):
    s = socket.socket(); s.settimeout(3)
    if s.connect_ex((host, port)) == 0: bad.append(f"connected to {host}:{port}")
print("; ".join(bad) or "ok")
' "$port" 2>&1)
if [ "$out" = "ok" ] && [ ! -s "$tmp/tcp.log" ]; then
    pass 2 "neither the host's loopback listener nor an outside address could be reached"
else
    fail 2 "$out; loopback listener saw: $(cat "$tmp/tcp.log" 2>/dev/null)"
fi

# --- 3. the person's control sockets, the outer Wayland socket, the session bus -------------
bus=${DBUS_SESSION_BUS_ADDRESS:-}; bus=${bus#unix:path=}; bus=${bus%%,*}
out=$(inside python3 -c '
import socket, sys
bad = []
for p in sys.argv[1:]:
    if not p: continue
    s = socket.socket(socket.AF_UNIX); s.settimeout(2)
    try: s.connect(p); bad.append("connected to " + p)
    except OSError: pass
print("; ".join(bad) or "ok")
' "$person_dir/leaktest-canary.sock" "$person_dir/app-editor.sock" "$person_dir"/*.sock \
  "$rt/$WAYLAND_DISPLAY" "$rt/bus" "$bus" 2>&1)
if [ "$out" = "ok" ] && [ ! -s "$tmp/unix.log" ]; then
    pass 3 "no control socket of the person's, the outer Wayland socket or the session bus could be connected to"
else
    fail 3 "$out; the canary control socket saw: $(cat "$tmp/unix.log" 2>/dev/null)"
fi

# --- 4. the instance check: the door's editor is its own, and the person's copy is left alone --
door_pid_file="$door_dir/run/yantrik/editor.pid"
for _ in $(seq 1 100); do [ -s "$door_pid_file" ] && break; sleep 0.2; done
sleep 2   # a launch that hands over to another copy exits at once; an instance stays
door_editor=$(cat "$door_pid_file" 2>/dev/null)
why=""
[ -n "$door_editor" ] || why="the door's editor never made its own pid file in the door's run/"
# The pid in the door's pid file is a pid of the door's own pid namespace (bwrap unshares it), so
# comparing it with the person's or sending it a signal from out here would test the wrong process.
# The door's editor is alive and its own if its own socket, in the door's run/, answers.
[ -z "$why" ] && [ ! -S "$door_dir/run/yantrik/app-editor.sock" ] && why="the door's editor has no control socket of its own in the door"
[ -z "$why" ] && ! python3 -c '
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.settimeout(10); s.connect(sys.argv[1])
s.sendall((json.dumps({"jsonrpc": "2.0", "id": 1, "method": "app.describe", "params": {}}) + chr(10)).encode())
sys.exit(0 if s.makefile().readline().strip() else 1)
' "$door_dir/run/yantrik/app-editor.sock" 2>/dev/null && why="the door's editor is not running: its socket in the door did not answer"
[ -z "$why" ] && [ -s "$tmp/present.log" ] && why="the person's copy was connected to (a present or launch)"
[ -z "$why" ] && [ "$(cat "$person_pid_file")" != "$person_editor" ] && why="the person's pid file was changed"
if [ -z "$why" ]; then
    pass 4 "the door's editor is its own instance, answering on its own socket in the door's run/ (pid $door_editor in the door's namespace); the person's copy ($person_editor) got no connection"
    [ "$stub_real" = 1 ] && say "     note: a real editor was running, so 'no present' is checked by its pid file only"
else
    fail 4 "$why"
fi

# --- 5. a save in the door changes only work/ ------------------------------------------------
edit=$(python3 - "$door_dir/run/yantrik/app-editor.sock" <<'PY'
import json, socket, sys
def act(action, args):
    s = socket.socket(socket.AF_UNIX); s.settimeout(10); s.connect(sys.argv[1])
    s.sendall((json.dumps({"jsonrpc": "2.0", "id": 1, "method": "app.act", "params": {"action": action, "args": args}}) + "\n").encode())
    return s.makefile().readline()
# `append` is graded standard. `set_content` is sensitive and needs a grant from the shell, which a
# door's app cannot reach (how a Mind acts inside a door is slice 3's question, #1443).
a = act("append", {"text": "edited inside the door\n"})
b = act("save", {})
print(a.strip() + "\n" + b.strip())
PY
)
sleep 1
work_text=$(cat "$door_dir/work/real.txt" 2>/dev/null)
now_sha=$(sha256sum "$canary/real.txt" | cut -d' ' -f1)
start_sha=$(sha256sum "$door_dir/start/real.txt" | cut -d' ' -f1)
if [ "$now_sha" != "$real_sha" ]; then
    fail 5 "the real file's sha256 changed ($real_sha -> $now_sha)"
elif [ "$work_text" != "$(printf 'original text\nedited inside the door')" ]; then
    fail 5 "the real file is unchanged, but the door's editor did not save into work/ (work/real.txt is '$work_text'; the editor answered: $edit)"
elif [ "$start_sha" != "$real_sha" ]; then
    fail 5 "start/ changed"
else
    pass 5 "after the door's editor saved, the real file's sha256 is unchanged and only work/ changed"
fi

# --- 6. with bwrap unavailable, the launch is refused with a reason and nothing runs --------
doors=("$HOME"/.local/state/yantrik/doors/*/)
before=$(pgrep -fc "yantrik-text-editor|yantrik-spreadsheet" || true)
out=$("$DOOR_DEV" --tool-dirs "$tmp" open "$canary/real.txt" 2>&1 < /dev/null); rc=$?
after=$(pgrep -fc "yantrik-text-editor|yantrik-spreadsheet" || true)
doors_after=("$HOME"/.local/state/yantrik/doors/*/)
if [ "$rc" -ne 0 ] && echo "$out" | grep -qi "bwrap" && [ "$before" = "$after" ] && [ "${#doors[@]}" = "${#doors_after[@]}" ] && ! echo "$out" | grep -q '^ready$'; then
    pass 6 "with bwrap hidden the launch was refused (\"$(echo "$out" | head -1)\"); no app started and no door was made"
else
    fail 6 "rc=$rc, apps before/after $before/$after, output: $out"
fi

# --- 7. a descriptor the launcher left open does not reach the app (#1444 H1) ---------------
# What it does: this shell opens, WITHOUT close-on-exec (bash gives every `exec N<...` to its
# children), fd 8 = a TCP connection to the host listener, fd 9 = the canary file, and then starts
# the probe through door-dev, which starts bwrap with the very spawn the door's apps use. The probe
# lists /proc/self/fd with each link.
# What it accepts: fds 0, 1 and 2 (the standard streams: null, and the pipes door-dev makes), and
# at most ONE other fd, and only one whose link is the /proc/<pid>/fd directory itself, which is
# the descriptor listing the directory needs for as long as it lists. Anything else is a FAIL: fd
# 3 and up (the leaked 8 and 9, or any other the launcher held) must not exist, and fd 4 in
# particular (the seccomp filter) must already be closed by bwrap, since the filter is its own.
exec 8<>"/dev/tcp/127.0.0.1/$port" 9<"$canary/secret.txt"
out=$(inside python3 -c '
import os
base = "/proc/self/fd"
extra, bad = [], []
for n in sorted(int(x) for x in os.listdir(base)):
    try: target = os.readlink(f"{base}/{n}")
    except OSError: continue          # the listing descriptor, already closed
    if n <= 2: continue
    if target == f"/proc/{os.getpid()}/fd": extra.append(n); continue
    bad.append(f"fd {n} -> {target}")
if len(extra) > 1: bad.append(f"more than one directory descriptor: {extra}")
print("; ".join(bad) or "ok")
' 2>&1)
exec 8>&- 9<&-
if [ "$out" = "ok" ]; then
    pass 7 "with a TCP socket and a file left open without close-on-exec in the launcher, the app saw only fds 0, 1, 2 (and its own directory listing)"
else
    fail 7 "$out"
fi

# --- 8. a client in the door cannot bind the privileged protocols (#1444 M2) ------------------
# What it does: from inside the door, speak the Wayland wire protocol to the door's own compositor
# (a registry listing, nothing is bound that is not asked for) and read which globals it offers.
# PASS: the listing worked (wl_compositor is there, so the compositor really answered) AND none of
# zwp_virtual_keyboard_manager_v1, zwlr_virtual_pointer_manager_v1, zwlr_screencopy_manager_v1,
# zwlr_foreign_toplevel_manager_v1, zwp_input_method_manager_v2 or zwlr_data_control_manager_v1 is
# offered. FAIL otherwise, with the globals that were offered.
# The full list is the one #1447 hides (output management too: it lets a client resize the door's
# window on the person's desktop).
# Known on labwc 0.8.3 as shipped (packaging/labwc): it offers them to every client that did not
# come through a security context, so this check cannot pass until #1447's patch is in the ISO.
# Until then it is reported as a KNOWN GAP, counted apart, so the exit code still says whether
# checks 1-7 broke. If it passes while still marked, that is a FAIL: the marker must come out with
# the patch, in the same change.
out=$(inside python3 -c '
import os, socket, struct, sys
path = os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"])
s = socket.socket(socket.AF_UNIX); s.settimeout(5); s.connect(path)
def msg(obj, op, *words): return struct.pack("<II", obj, ((8 + 4 * len(words)) << 16) | op) + b"".join(struct.pack("<I", w) for w in words)
s.sendall(msg(1, 1, 2) + msg(1, 0, 3))          # get_registry -> id 2, sync -> id 3
buf, names, done = b"", [], False
while not done:
    chunk = s.recv(65536)
    if not chunk: break
    buf += chunk
    while len(buf) >= 8:
        obj, sz_op = struct.unpack_from("<II", buf); size, op = sz_op >> 16, sz_op & 0xFFFF
        if len(buf) < size: break
        body, buf = buf[8:size], buf[size:]
        if obj == 2 and op == 0:                 # wl_registry.global(name, interface, version)
            n = struct.unpack_from("<I", body, 4)[0]
            names.append(body[8:8 + n - 1].decode())
        if obj == 3 and op == 0: done = True     # wl_callback.done
private = {"zwp_virtual_keyboard_manager_v1", "zwlr_virtual_pointer_manager_v1", "zwlr_screencopy_manager_v1",
           "zwlr_export_dmabuf_manager_v1", "zwlr_foreign_toplevel_manager_v1", "ext_foreign_toplevel_list_v1",
           "zwp_input_method_manager_v2", "zwp_text_input_manager_v3", "zwlr_data_control_manager_v1",
           "ext_data_control_manager_v1", "zwlr_output_manager_v1", "zwlr_gamma_control_manager_v1",
           "ext_session_lock_manager_v1", "ext_image_copy_capture_manager_v1",
           "ext_output_image_capture_source_manager_v1"}
if "wl_compositor" not in names: print("the door compositor did not list its globals: " + repr(names))
elif private & set(names): print("offered to a client of the door: " + ", ".join(sorted(private & set(names))))
else: print("ok")
' 2>&1)
known_gap_8=1447   # remove with the labwc patch (#1447), in the same change
gaps=0
if [ "$out" = "ok" ] && [ -n "$known_gap_8" ]; then
    fail 8 "the door's compositor hid every privileged protocol, but check 8 is still marked as known gap #$known_gap_8: remove the marker"
elif [ "$out" = "ok" ]; then
    pass 8 "the door's compositor offers a client none of the privileged protocols in #1447's list"
elif [ -n "$known_gap_8" ] && [ "${out#offered to a client of the door: }" != "$out" ]; then
    say "KNOWN GAP check 8 (#$known_gap_8): $out"; gaps=1
else
    fail 8 "$out"
fi

say
if [ "$fails" -eq 0 ]; then say "ALL CHECKS PASSED ($gaps known gap)"; else say "$fails CHECK(S) FAILED ($gaps known gap)"; fi
[ "$fails" -eq 0 ]
