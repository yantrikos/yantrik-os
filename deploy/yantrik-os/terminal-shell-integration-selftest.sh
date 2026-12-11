#!/bin/bash
# The marks Yantrik Terminal's bash integration prints (#1661): bash deploy/yantrik-os/terminal-shell-integration-selftest.sh
#
# Starts a real bash on a pty with the script as its rcfile, types into it and reads back the OSC
# 133 and OSC 7 marks in the order they came. Needs bash and python3; nothing else, no VM.
set -u
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/selftest-lib.sh"
command -v python3 >/dev/null || { echo "SKIP: needs python3"; exit 0; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/home" "$work/a b"

# marks <home> <env assignments...> -- <lines to type>: the marks, one per line: A B C D;n P:<dir>
marks() {
  python3 -I - "$here/terminal-shell-integration.bash" "$@" <<'PY'
import os, pty, re, select, sys, time
rc, home, term, *lines = sys.argv[1:]
NONCE = "n0nce-1661"
env = {"PATH": os.environ["PATH"], "HOME": home, "TERM": "xterm-256color", "HOSTNAME": "box"}
# The Terminal gives a shell its nonce on an inherited pipe, fd 3; never in the environment.
rd = wr = None
if term == "ours":
    rd, wr = os.pipe()
    os.write(wr, (NONCE + "\n").encode())
    os.close(wr)
pid, fd = pty.fork()
if pid == 0:
    if rd is not None:
        os.dup2(rd, 3)
        os.set_inheritable(3, True)
    os.chdir(home)
    os.execve("/bin/bash", ["bash", "--rcfile", rc, "-i"], env)
buf = b""
def drain(t):
    global buf
    end = time.time() + t
    while time.time() < end:
        if select.select([fd], [], [], 0.05)[0]:
            try:
                buf += os.read(fd, 4096)
            except OSError:
                return
drain(1.0)
for line in lines:
    os.write(fd, line.encode().replace(b"\\n", b"\n") + b"\n")
    drain(0.6)
os.write(fd, b"exit\n")
drain(0.3)
out = []
n = NONCE.encode()
for m in re.finditer(rb"\x1b\](133;([ABC]);" + n + rb"|133;D;(\d+);" + n + rb"|7;" + n + rb";file://box([^\x07]*))\x07", buf):
    if m.group(2):
        out.append(m.group(2).decode())
    elif m.group(3):
        out.append("D;" + m.group(3).decode())
    else:
        out.append("P:" + m.group(4).decode())
# Every OSC 133 and OSC 7 that was printed carries the nonce: none without it.
bare = len(re.findall(rb"\x1b\](133|7);", buf)) - len(out)
if bare:
    out.append("BARE:%d" % bare)
print("\n".join(out))
PY
}
flat() { tr '\n' ' ' | sed 's/ $//'; }

echo "terminal integration"
h="$work/home"

got="$(marks "$h" ours "true" | flat)"
# The last C is the harness's own `exit`.
is "a prompt, a command, the next prompt" "P:$h A B C D;0 P:$h A B C" "$got"

got="$(marks "$h" ours "false" | flat)"
has "a failed command ends with its status" "C D;1" "$got"

got="$(marks "$h" ours 'echo one; \\\necho two' | flat)"
has "a command on two lines is one command" "A B C D;0 P:$h A B" "$got"
lacks "a command on two lines has no extra mark inside" "C C" "$got"

got="$(marks "$h" ours 'cd "'"$work"'/a b"' | flat)"
has "the directory is reported, a space as %20" "P:$work/a%20b" "$got"

printf '%s\n' 'PS1="mine> "; PROMPT_COMMAND="echo ran-theirs >> '"$work"'/theirs"' > "$h/.bashrc"
got="$(marks "$h" ours "true" | flat)"
has "a PROMPT_COMMAND of the person's still gets its marks" "A B C D;0" "$got"
has "and still runs" "ran-theirs" "$(cat "$work/theirs" 2>/dev/null)"
got="$(marks "$h" ours 'PS1="new> "' 'true' | flat)"
has "a PS1 the person sets later is marked again" "D;0 P:$h A B C D;0" "$got"

lacks "every mark carries the nonce" "BARE" "$(marks "$h" ours "true" | flat)"
marks "$h" ours "env | grep -c -e YANTRIK -e n0nce > $work/envcount" >/dev/null
is "the environment of the shell has no nonce and no YANTRIK variable" "0" "$(cat "$work/envcount" 2>/dev/null)"
marks "$h" ours "sh -c 'tr \"\\0\" \"\\n\" < /proc/\$PPID/environ | grep -c n0nce > $work/proc'" >/dev/null
is "/proc/<shell>/environ holds no nonce" "0" "$(cat "$work/proc" 2>/dev/null)"
marks "$h" ours "[ -e /proc/\$\$/fd/3 ] && echo open > $work/fd || echo closed > $work/fd" >/dev/null
is "fd 3 is closed in the shell" "closed" "$(cat "$work/fd" 2>/dev/null)"
marks "$h" ours "sh -c '[ -e /proc/\$\$/fd/3 ] && echo open || echo closed' > $work/fdc" >/dev/null
is "and in its children" "closed" "$(cat "$work/fdc" 2>/dev/null)"
printf '%s\n' 'ls /proc/$$/fd > '"$work"'/atrc.fds; [ -e /proc/$$/fd/3 ] && echo open > '"$work"'/atrc || echo closed > '"$work"'/atrc' > "$h/.bashrc"
marks "$h" ours "true" >/dev/null
is "fd 3 is closed before the person's own ~/.bashrc runs" "closed" "$(cat "$work/atrc" 2>/dev/null)"
printf '%s\n' 'export PS1="\\u\\$ "' > "$h/.bashrc"
marks "$h" ours "env | grep -c n0nce > $work/psenv; sh -c 'echo \"\$PS1\"' > $work/psecho" >/dev/null
is "an exported PS1 carries no nonce to a child's environment" "0" "$(cat "$work/psenv" 2>/dev/null)"
lacks "and a child's PS1 holds no nonce" "n0nce" "$(cat "$work/psecho" 2>/dev/null)"
has "the prompt holds names, not values" '${__yt_a}' "$(cat "$work/psecho" 2>/dev/null)"
got="$(marks "$h" ours "true" | flat)"
has "an exported PS1 is still marked" "A B C D;0" "$got"
printf '%s\n' 'PS1="mine> "; PROMPT_COMMAND="echo ran-theirs >> '"$work"'/theirs"' > "$h/.bashrc"
got="$(marks "$h" other "true" | flat)"
is "outside Yantrik Terminal (no nonce on fd 3): no marks at all" "" "$got"
echo 'PS1="mine> "' > "$h/.bashrc"
out="$(cd "$h" && HOME="$h" bash --rcfile "$here/terminal-shell-integration.bash" -c 'echo "[$PS1]"' 2>&1)"
is "not interactive: nothing added, ~/.bashrc still read" "[]" "$out"

[ "$fails" = 0 ] && echo "terminal integration: all ok" || { echo "terminal integration: $fails FAILED"; exit 1; }
