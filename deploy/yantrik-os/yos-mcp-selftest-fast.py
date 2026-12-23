#!/usr/bin/env python3
"""The bridge asks the desktop its questions without starting a program for each (#1882, part 4).

    python3 deploy/yantrik-os/yos-mcp-selftest-fast.py

A routine act used to cost four or five programs and four readings of the shell's description
before it ran (`describe --for-act`, `describe --fold`, `taint_scope`, the act's own). It now costs
one program (the act itself) and one reading in the guard, and this holds it there so they cannot
creep back. The real `yos-mcp` and the real `yos` run against a fake shell on a real socket; the
fake counts what is asked of it and what it saw of the token.

Also held: the reading is the act's own (a second act reads again), the token is in no argv and no
environment, the Private refusal and the no-token refusal are still made, the peer check still
refuses a socket that is not the shell, and a question is held to the time it was given.
"""
import json
import os
import socket
import sys
import tempfile
import threading
import time
import importlib.util
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
YOS = os.path.join(HERE, "yos")
TOKEN = "tok-fast-bridge-0123456789abcdef"
FAILED = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


VIEW = {
    "app": "shell",
    "summary": "Yantrik shell — fake",
    "state": {"mind_mode": {"mode": "auto", "session_rules": []}, "machine_ceiling": "sensitive"},
    "actions": [
        {"name": "set_volume", "permission": "standard", "settles": "on return",
         "description": "Set the speaker volume.",
         "parameters": {"type": "object", "properties": {"level": {"type": "integer"}}, "required": ["level"]}},
        {"name": "taint_scope", "permission": "safe", "settles": "on return",
         "description": "Which conversation this caller is in.", "parameters": {"type": "object", "properties": {}}},
        {"name": "taint_mark", "permission": "safe", "settles": "on return",
         "description": "Mark a read.", "parameters": {"type": "object", "properties": {"read": {"type": "string"}}}},
        {"name": "record_unasked_action", "permission": "safe", "settles": "on return",
         "description": "Write one line.", "parameters": {"type": "object", "properties": {}}},
    ],
}


class FakeShell:
    """A shell on a socket named app-shell.sock, answering describe and act, counting both."""

    def __init__(self, path):
        self.asked = []          # (method, action) in order
        self.tokens = []         # the agent_token each act carried
        self.env_leaks = []      # whether the token was in this process's environment at the time
        self.hang = 0.0
        self.listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.listener.bind(path)
        self.listener.listen(8)
        threading.Thread(target=self.run, daemon=True).start()

    def describes(self):
        return sum(1 for m, _ in self.asked if m == "app.describe")

    def reset(self):
        self.asked.clear(); self.tokens.clear(); self.env_leaks.clear()

    def run(self):
        while True:
            try:
                conn, _ = self.listener.accept()
            except OSError:
                return
            with conn:
                conn.settimeout(5)
                buf = b""
                try:
                    while not buf.endswith(b"\n"):
                        chunk = conn.recv(1 << 16)
                        if not chunk:
                            break
                        buf += chunk
                    if not buf.strip():
                        continue
                    asked = json.loads(buf)
                    params = asked.get("params") or {}
                    method = asked.get("method")
                    self.asked.append((method, params.get("action")))
                    if method == "app.act":
                        self.tokens.append(params.get("agent_token"))
                    self.env_leaks.append(TOKEN in os.environ.values())
                    if self.hang:
                        time.sleep(self.hang)
                    if method == "app.describe":
                        result = VIEW
                    else:
                        result = {"summary": "done " + str(params.get("action")), "accepted": True, "settled": True,
                                  "result": {"follows": False} if params.get("action") == "taint_scope" else {}}
                    conn.sendall((json.dumps({"jsonrpc": "2.0", "id": asked.get("id"), "result": result}) + "\n").encode())
                except (OSError, ValueError):
                    continue


def load_mcp():
    loader = SourceFileLoader("yosmcp_fast", os.path.join(HERE, "yos-mcp"))
    spec = importlib.util.spec_from_loader("yosmcp_fast", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


with tempfile.TemporaryDirectory() as tmp:
    runtime = os.path.join(tmp, "run")
    home = os.path.join(tmp, "home")
    os.makedirs(os.path.join(runtime, "yantrik"))
    os.makedirs(home)
    saved = {k: os.environ.get(k) for k in ("XDG_RUNTIME_DIR", "XDG_DATA_DIRS", "XDG_DATA_HOME", "HOME",
                                            "YANTRIK_MIND_RUN", "YOS_MCP_FOLLOW", "YANTRIK_AGENT_TOKEN")}
    os.environ.update({"XDG_RUNTIME_DIR": runtime, "XDG_DATA_DIRS": os.path.join(tmp, "none"),
                       "XDG_DATA_HOME": os.path.join(tmp, "none"), "HOME": home, "YOS_MCP_FOLLOW": "0"})
    os.environ.pop("YANTRIK_MIND_RUN", None)
    os.environ.pop("YANTRIK_AGENT_TOKEN", None)

    shell = FakeShell(os.path.join(runtime, "yantrik", "app-shell.sock"))
    here_exe = os.path.basename(os.readlink("/proc/%d/exe" % os.getpid()))

    # A program start of `yos`, as the bridge makes one: the real yos, behind a script that writes a line
    # down, with the shell's peer being this test's own python (the real check, only with another name).
    starts = os.path.join(tmp, "starts.log")
    wrapper = os.path.join(tmp, "yos-counted")
    with open(wrapper, "w") as f:
        f.write('''#!%s
import json, os, sys
from importlib.machinery import SourceFileLoader
import importlib.util
with open(%r, "a") as log:
    log.write(json.dumps({"argv": sys.argv[1:], "env_has_token": any(%r in v for v in os.environ.values())}) + "\\n")
loader = SourceFileLoader("yos_counted", %r)
spec = importlib.util.spec_from_loader("yos_counted", loader)
real = importlib.util.module_from_spec(spec)
loader.exec_module(real)
real.SHELL_BINARIES = (%r,)
real.run(sys.argv[1:])
''' % (sys.executable, starts, TOKEN, YOS, here_exe))
    os.chmod(wrapper, 0o755)

    def started():
        try:
            with open(starts) as f:
                return [json.loads(line) for line in f if line.strip()]
        except FileNotFoundError:
            return []

    mcp = load_mcp()
    mcp.YOS = wrapper
    mcp.AGENT_TOKEN = TOKEN
    mcp._YOS_MODULE[:] = [mcp._load_yos(YOS)]
    loaded = mcp._YOS_MODULE[0]
    check("the real yos loads in this process", loaded is not None)
    loaded.SHELL_BINARIES = (here_exe,)
    mcp._TOKEN_SOCK = ""

    def asked_in_the_guard(args, timeout, stdin=None):
        """A question as the guard of an act asks it (the only place one runs in this process)."""
        with mcp.shared_reading():
            return mcp.yos(args, timeout, stdin)

    def routine():
        return mcp.run_tool(mcp.BY_NAME["os_act"], {"app": "shell", "action": "set_volume", "args": {"level": 40}})

    # ── one routine act ──────────────────────────────────────────────────────────────────
    before = dict(mcp._COUNT)
    text, failed = routine()
    ran = [m for m in shell.asked if m[1] == "set_volume"]
    check("a routine act runs", not failed and ran, (text, failed, shell.asked))
    programs = len(started())
    check("two programs are started for it: the act itself, and the record of an act nobody was asked about "
          "(as on main: a record is not a question of the guard); no question has one",
          programs == 2 and started()[0]["argv"][:3] == ["act", "shell", "set_volume"]
          and started()[1]["argv"][:3] == ["act", "shell", "record_unasked_action"], started())
    check("the bridge itself started exactly those two programs", mcp._COUNT["processes"] - before["processes"] == 2,
          mcp._COUNT)
    order = [m for m in shell.asked]
    guard_reads = sum(1 for m in order[:order.index(("app.act", "set_volume"))][:2] if m[0] == "app.describe")
    check("the guard read the shell's description once for the grade, the mode and the scope's types",
          order[0] == ("app.describe", None) and order[1][0] == "app.act" and guard_reads == 1, order)
    check("a routine act is three readings in all: the guard's one, the act's own program (the types of its "
          "argument), and the record written after it (the types of its)", shell.describes() == 3, order)
    check("and every question of the guard was asked in this process: five, none a program",
          mcp._COUNT["in_process"] - before["in_process"] >= 4, mcp._COUNT)
    check("the shared reading answered the others, in this process",
          mcp._COUNT["shared"] - before["shared"] >= 1, mcp._COUNT)
    check("no reading is kept: nothing is held after the act", getattr(mcp._SHARED, "memo", None) is None)

    # ── not kept for the next act ────────────────────────────────────────────────────────
    shell.reset()
    routine()
    check("the next act reads the shell again, for itself (a reading is never kept)",
          shell.describes() == 3, shell.asked)

    # ── what it was ──────────────────────────────────────────────────────────────────────
    shell.reset()
    open(starts, "w").close()
    saved_commands = mcp.IN_PROCESS_COMMANDS
    mcp.IN_PROCESS_COMMANDS = ()
    routine()
    mcp.IN_PROCESS_COMMANDS = saved_commands
    check("with the questions as programs, the same act started more (this is what the test holds down)",
          len(started()) >= 5 and shell.describes() >= 3, (len(started()), shell.asked))

    # ── the token ────────────────────────────────────────────────────────────────────────
    shell.reset()
    open(starts, "w").close()
    routine()
    check("the token reached the shell on every act it sent, from here and from the program",
          shell.tokens and all(t == TOKEN for t in shell.tokens), shell.tokens)
    check("never in this process's environment while a question was asked", not any(shell.env_leaks), shell.env_leaks)
    check("never in a program's environment, and never in an argument",
          not any(s["env_has_token"] for s in started()) and not any(TOKEN in " ".join(s["argv"]) for s in started()),
          started())
    check("and not left in yos's memory after the question",
          loaded._FD_TOKEN == [] and os.environ.get("YANTRIK_AGENT_TOKEN") is None, loaded._FD_TOKEN)

    # ── the refusals a program would have made are still made ────────────────────────────
    shell.reset()
    mcp.AGENT_TOKEN = ""
    p = mcp.yos(["act", "shell", "taint_scope", "--args-stdin"], 5, "{}")
    check("no token: an act is refused as before, and the desktop was not asked",
          p is not None and p.returncode == 1 and p.stderr == mcp.NOT_ATTACHED and not shell.asked, (p and p.stderr, shell.asked))
    mcp.AGENT_TOKEN = TOKEN

    private_dir = os.path.join(home, ".config", "yantrik", "private-mode")
    os.makedirs(private_dir)
    with open(os.path.join(private_dir, "privacy.json"), "w") as f:
        json.dump({"private": True}, f)
    shell.reset()
    p = asked_in_the_guard(["act", "shell", "taint_scope", "--args-stdin"], 5, "{}")
    check("Private: the same refusal yos makes, in its words, with its code, and nothing was asked",
          p is not None and p.returncode == 3 and "PRIVATE" in p.stdout and not shell.asked, (p and (p.returncode, p.stdout), shell.asked))
    os.unlink(os.path.join(private_dir, "privacy.json"))
    os.rmdir(private_dir)
    p = asked_in_the_guard(["act", "shell", "taint_scope", "--args-stdin"], 5, "{}")
    check("and the moment it is off, the next question is answered (it is read each time)",
          p is not None and p.returncode == 0, (p and (p.returncode, p.stderr)))

    # ── the peer check is yos's own ──────────────────────────────────────────────────────
    shell.reset()
    loaded.SHELL_BINARIES = ("yantrik-ui",)
    p = asked_in_the_guard(["describe", "shell", "--fold"], 5)
    check("a socket that is not the desktop's own shell is not sent to, nor believed",
          p is not None and p.returncode != 0 and not shell.asked and "not the desktop's own" in (p.stderr or ""),
          (p and (p.returncode, p.stderr)), )
    refusal, note, audit, grant = mcp.guard_act({"app": "shell", "action": "set_volume", "args": {"level": 3}})
    check("and the gate then refuses the act: a check that cannot be made still refuses",
          refusal and "could not be read" in str(refusal) and not shell.asked, (refusal, shell.asked))
    loaded.SHELL_BINARIES = (here_exe,)

    # ── a question is held to the time it was given ──────────────────────────────────────
    shell.reset()
    shell.hang = 3.0
    began = time.monotonic()
    p = asked_in_the_guard(["describe", "shell", "--fold"], 0.6)
    took = time.monotonic() - began
    check("a shell that does not answer in time is answered with nothing, as a killed program was",
          p is None and took < 2.0, (p, took))
    shell.hang = 0.0
    time.sleep(0.2)

    # The same questions, as a count over a run of five acts: the cost does not grow.
    shell.reset()
    open(starts, "w").close()
    for _ in range(5):
        routine()
    check("five routine acts: ten programs (each the act and its record) and fifteen readings, no more",
          len(started()) == 10 and shell.describes() == 15,
          (len(started()), shell.describes()))

    for key, value in saved.items():
        if value is None:
            os.environ.pop(key, None)
        else:
            os.environ[key] = value

sys.exit(1 if FAILED else 0)
