#!/usr/bin/env python3
"""The fast bridge decides exactly as main does, whatever else the bridge is doing (#1882, part 4, round 2).

    python3 deploy/yantrik-os/yos-mcp-selftest-fast-guard.py

`yos-mcp-selftest-fast.py` holds the speed. This holds what the speed may never cost: no question of
an act's guard is slower or less certain than it would be as a program, because of another call, a
slow socket, a long reply or a refusal. The real `yos-mcp` and the real `yos` run against fake sockets
that stall, drip, never stop, refuse with a grant and impersonate; two calls run at once.

  B1  in-process only for the guard's own questions; never waits for the lock; one deadline for a whole
      question and a size limit on its reply; a grant refusal is returned, never waited out; a scope
      that cannot be read is not "clean"
  S1  a reading is shared only when it came over the socket that passed the shell check
  S2  the token is read once per call: the copy that was checked is the copy that is sent
  S3  one case for every guard the review broke without a test noticing
"""
import importlib.util
import json
import os
import socket
import sys
import tempfile
import threading
import time
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
YOS = os.path.join(HERE, "yos")
TOKEN = "tok-fast-guard-0123456789abcdef"
FAILED = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


def within(seconds, fn):
    """`fn()` run on a thread of its own: (finished, value, seconds taken). A call that never ends is a
    failure of the test, not a hang of it."""
    box = {}

    def go():
        try:
            box["v"] = fn()
        except BaseException as e:  # noqa: BLE001
            box["e"] = e

    began = time.monotonic()
    t = threading.Thread(target=go, daemon=True)
    t.start()
    t.join(seconds)
    return (not t.is_alive()), box.get("v", box.get("e")), time.monotonic() - began


def view(mode):
    def act(name, permission="standard", props=None):
        return {"name": name, "permission": permission, "settles": "on return", "description": name,
                "parameters": {"type": "object", "properties": props or {}}}
    return {
        "app": "shell", "summary": "Yantrik shell — fake",
        "state": {"mind_mode": {"mode": mode, "session_rules": []}, "machine_ceiling": "sensitive"},
        "actions": [act("set_volume", "standard", {"level": {"type": "integer"}}),
                    act("send_message", "standard", {"text": {"type": "string"}}),
                    act("taint_scope", "safe"), act("taint_mark", "safe", {"read": {"type": "string"}}),
                    act("record_unasked_action", "safe"), act("request_approval", "safe"),
                    act("approval_status", "safe"), act("reach_of", "safe")],
    }


class Fake:
    """A socket named `app-<name>.sock` that answers describe and act, one thread a connection, and can
    stall, drip, never stop, send too much, refuse with a grant, or call a hook when asked."""

    def __init__(self, directory, name):
        self.name = name
        self.asked = []              # (method, action, params)
        self.mode = "auto"
        self.delay = {}              # "describe" or an action -> seconds before it answers
        self.drip = set()            # keys answered a byte every 0.3 s
        self.endless = set()         # keys answered with bytes that never end a line
        self.huge = set()            # keys answered with a valid line far over any describe
        self.grant = set()           # keys refused with the shell's "ask first" marker
        self.refuse = {}             # key -> the words of a plain refusal
        self.hook = {}               # key -> callable(params), called when the request is read
        self.read = []               # what taint_scope says this conversation has read
        self.denied = False
        self.sent = 0
        self.mid = []                # run while a question is being answered
        path = os.path.join(directory, "app-%s.sock" % name)
        self.listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.listener.bind(path)
        self.listener.listen(32)
        threading.Thread(target=self.accept, daemon=True).start()

    def reset(self):
        self.asked.clear()
        self.delay.clear(); self.drip.clear(); self.endless.clear(); self.huge.clear(); self.grant.clear()
        self.refuse.clear()
        self.hook.clear(); self.mid.clear()
        self.read = []; self.denied = False; self.mode = "auto"

    def count(self, action=None, method="app.act"):
        return sum(1 for m, a, _ in list(self.asked) if m == method and (action is None or a == action))

    def accept(self):
        while True:
            try:
                conn, _ = self.listener.accept()
            except OSError:
                return
            threading.Thread(target=self.handle, args=(conn,), daemon=True).start()

    def handle(self, conn):
        with conn:
            conn.settimeout(10)
            buf = b""
            try:
                while not buf.endswith(b"\n"):
                    chunk = conn.recv(1 << 16)
                    if not chunk:
                        return
                    buf += chunk
                asked = json.loads(buf)
                params = asked.get("params") or {}
                method = asked.get("method")
                action = params.get("action") if method == "app.act" else None
                key = action or "describe"
                self.asked.append((method, action, params))
                for fn in list(self.mid):
                    fn(params)
                if key in self.hook:
                    self.hook[key](params)
                if self.delay.get(key):
                    time.sleep(self.delay[key])
                if method == "app.describe":
                    result = view(self.mode)
                else:
                    if action == "taint_scope":
                        payload = ({"follows": True, "scope": "ab" * 8, "read": list(self.read), "kind": "lens"}
                                   if self.read else {"follows": False})
                    elif action == "request_approval":
                        payload = {"request_id": "r1", "status": "pending"}
                    elif action == "approval_status":
                        payload = {"status": "denied" if self.denied else "pending"}
                    elif action == "window_describe":
                        payload = {"reply": view("auto")}
                    else:
                        payload = {"ok": True}
                    result = {"summary": "done " + str(action), "accepted": True, "settled": True, "result": payload}
                if key in self.refuse:
                    conn.sendall((json.dumps({"jsonrpc": "2.0", "id": 1, "error": {"code": -32000,
                                                                                   "message": self.refuse[key]}}) + "\n").encode())
                    return
                if key in self.grant:
                    reply = {"jsonrpc": "2.0", "id": 1, "error": {"code": -32001, "message":
                             "shell.%s is graded `sensitive` and needs the person's Allow. GRANT: ask first" % key}}
                    conn.sendall((json.dumps(reply) + "\n").encode())
                    return
                line = (json.dumps({"jsonrpc": "2.0", "id": 1, "result": result}) + "\n").encode()
                if key in self.endless:
                    while True:
                        conn.sendall(b"x" * 65536)
                        self.sent += 65536
                if key in self.huge:
                    line = (json.dumps({"jsonrpc": "2.0", "id": 1, "result": {"summary": "y" * (6 << 20)}}) + "\n").encode()
                if key in self.drip:
                    for i in range(len(line)):
                        conn.sendall(line[i:i + 1])
                        time.sleep(0.3)
                    return
                conn.sendall(line)
            except (OSError, ValueError):
                return


def load_mcp():
    loader = SourceFileLoader("yosmcp_fast_guard", os.path.join(HERE, "yos-mcp"))
    spec = importlib.util.spec_from_loader("yosmcp_fast_guard", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


with tempfile.TemporaryDirectory() as tmp:
    runtime = os.path.join(tmp, "run")
    home = os.path.join(tmp, "home")
    sockdir = os.path.join(runtime, "yantrik")
    os.makedirs(sockdir)
    os.makedirs(home)
    saved = {k: os.environ.get(k) for k in ("XDG_RUNTIME_DIR", "XDG_DATA_DIRS", "XDG_DATA_HOME", "HOME",
                                            "YANTRIK_MIND_RUN", "YOS_MCP_FOLLOW", "YANTRIK_AGENT_TOKEN",
                                            "YOS_START_DEADLINE")}
    os.environ.update({"XDG_RUNTIME_DIR": runtime, "XDG_DATA_DIRS": os.path.join(tmp, "none"),
                       "XDG_DATA_HOME": os.path.join(tmp, "none"), "HOME": home, "YOS_MCP_FOLLOW": "0"})
    os.environ.pop("YANTRIK_MIND_RUN", None)
    os.environ.pop("YANTRIK_AGENT_TOKEN", None)
    os.environ.pop("YOS_START_DEADLINE", None)

    shell = Fake(sockdir, "shell")
    slow = Fake(sockdir, "slowapp")       # an app whose description takes its time
    fake_yantrik = Fake(sockdir, "yantrik")   # another process, answering to the shell's other name
    here_exe = os.path.basename(os.readlink("/proc/%d/exe" % os.getpid()))

    wrapper = os.path.join(tmp, "yos-counted")
    with open(wrapper, "w") as f:
        f.write('''#!%s
import sys
from importlib.machinery import SourceFileLoader
import importlib.util
loader = SourceFileLoader("yos_counted", %r)
spec = importlib.util.spec_from_loader("yos_counted", loader)
real = importlib.util.module_from_spec(spec)
loader.exec_module(real)
real.SHELL_BINARIES = (%r,)
real.run(sys.argv[1:])
''' % (sys.executable, YOS, here_exe))
    os.chmod(wrapper, 0o755)

    mcp = load_mcp()
    mcp.YOS = wrapper
    mcp.AGENT_TOKEN = TOKEN
    mcp._YOS_MODULE[:] = [mcp._load_yos(YOS)]
    loaded = mcp._YOS_MODULE[0]
    check("the real yos loads in this process", loaded is not None)
    loaded.SHELL_BINARIES = (here_exe,)
    mcp._TOKEN_SOCK = ""
    mcp.SHELL_CALL_TIMEOUT = 2
    mcp.APPROVAL_WAIT = 2          # a card nobody answers is given up on quickly here

    def everything_reset():
        for f in (shell, slow, fake_yantrik):
            f.reset()
        mcp.AGENT_TOKEN = TOKEN
        # a bridge that has read something private keeps it (that is the design); each case starts clean
        with mcp._SCOPE_LOCK:
            mcp._SAW_PRIVATE.clear(); mcp._UNMARKED.clear(); mcp._LEFT.clear(); mcp._VISITED.clear()
            mcp._SCOPE["id"] = None; mcp._SCOPE["kind"] = None; mcp._LENS["follows"] = None

    def counted():
        return dict(mcp._COUNT)

    def delta(before):
        now = counted()
        return {k: now[k] - before[k] for k in now}

    def guard_question(args, timeout=5, stdin=None):
        with mcp.shared_reading():
            return mcp.yos(args, timeout, stdin)

    # ── B1.1: in-process only for the questions of an act's guard ───────────────────────────
    everything_reset()
    b = counted()
    p = mcp.yos(["describe", "shell", "--fold"], 5)
    d = delta(b)
    check("B1.1 a question asked outside an act's guard is a program, as on main",
          p is not None and p.returncode == 0 and d["processes"] == 1 and d["in_process"] == 0, (d, p and p.stderr))
    b = counted()
    text, failed = mcp.run_tool(mcp.BY_NAME["os_describe"], {"app": "shell"})
    d = delta(b)
    check("B1.1 os_describe is a program, as on main, and never takes the lock",
          not failed and d["processes"] >= 1 and d["in_process"] == 0, (d, text[:200]))
    b = counted()
    guard_question(["describe", "shell", "--fold"])
    guard_question(["act", "shell", "taint_scope", "--args-stdin"], 5, "{}")
    d = delta(b)
    check("B1.1 the guard's own questions (the description, the scope) run in this process",
          d["in_process"] == 2 and d["processes"] == 0, d)
    for action, body in (("approval_status", {"request_id": "r1"}), ("record_unasked_action", {"app": "shell"}),
                         ("request_approval", {"app": "shell", "action": "set_volume"}),
                         ("taint_mark", {"read": "x"})):
        b = counted()
        guard_question(["act", "shell", action, "--args-stdin"], 5, json.dumps(body))
        d = delta(b)
        check("B1.1 %s is a program even inside the guard: a poll, a record and a card are not the guard's questions"
              % action, d["processes"] == 1 and d["in_process"] == 0, d)

    # ── B1.2: never wait for the lock ───────────────────────────────────────────────────────
    everything_reset()
    b = counted()
    mcp._YOS_LOCK.acquire()
    try:
        done, p, took = within(8, lambda: guard_question(["describe", "shell", "--fold"], 5))
    finally:
        mcp._YOS_LOCK.release()
    d = delta(b)
    check("B1.2 a question that finds the lock taken runs as a program at once, and is answered",
          done and p is not None and p.returncode == 0 and took < 3 and d["processes"] == 1 and d["in_process"] == 0,
          (done, took, d, p and p.stderr))
    check("B1.2 and it left the lock as it found it (taken, then freed by its owner)", mcp._YOS_LOCK.acquire(blocking=False))
    mcp._YOS_LOCK.release()

    # ── B1 a): a slow os_describe, and an act that raised a card on main ────────────────────
    # The mind's os_describe of a slow app starts as the guard's first question is answered, and so is
    # in the lock's queue when the guard asks for the scope (5 s on main's bridge, 1 s here).
    slow_calls = []

    def slow_describe_once(params):
        if slow_calls:
            return
        def later():
            time.sleep(0.1)           # while the guard's own question is being answered
            mcp.run_tool(mcp.BY_NAME["os_describe"], {"app": "slowapp"})

        t = threading.Thread(target=later, daemon=True)
        slow_calls.append(t)
        t.start()

    outcomes = []
    mcp.SCOPE_CALL_TIMEOUT = 1
    mcp.APPROVAL_WAIT = 2
    for _ in range(3):
        everything_reset()
        slow_calls.clear()
        shell.read = ["a private note"]          # this conversation has read something private
        slow.delay["describe"] = 3.0
        shell.delay["reach_of"] = 0.4          # the guard's question just before its second look at the scope
        shell.hook["reach_of"] = slow_describe_once
        text, failed = mcp.run_tool(mcp.BY_NAME["os_act"], {"app": "shell", "action": "send_message", "args": {"text": "hi"}})
        outcomes.append((shell.count("request_approval"), shell.count("send_message")))
        for t in slow_calls:
            t.join(6)
    check("B1 a) with a slow os_describe running, an act from a conversation that read private state raised its card "
          "(main: every time) and did not run unasked", all(c >= 1 and ran == 0 for c, ran in outcomes), outcomes)
    mcp.SCOPE_CALL_TIMEOUT = 5
    mcp.APPROVAL_WAIT = 2

    # ── B1 b): the record of an unasked act, behind a slow os_describe ──────────────────────
    everything_reset()
    slow.delay["describe"] = 3.0
    started_describe = []

    def slow_describe_now(params):
        t = threading.Thread(target=lambda: mcp.run_tool(mcp.BY_NAME["os_describe"], {"app": "slowapp"}), daemon=True)
        t.start()
        started_describe.append(t)
        time.sleep(0.3)

    shell.hook["set_volume"] = slow_describe_now
    text, failed = mcp.run_tool(mcp.BY_NAME["os_act"], {"app": "shell", "action": "set_volume", "args": {"level": 30}})
    for t in started_describe:
        t.join(6)
    check("B1 b) the shell got the record of the unasked act, though an os_describe was running when it was written",
          not failed and shell.count("record_unasked_action") == 1 and "could NOT be written" not in text,
          (failed, shell.count("record_unasked_action"), text[-300:]))

    # ── B1 c): a person's "no", read behind a slow os_describe ──────────────────────────────
    everything_reset()
    slow.delay["describe"] = 9.0
    shell.read = ["a private note"]
    shell.denied = True
    started_describe.clear()
    shell.hook["request_approval"] = slow_describe_now
    mcp.APPROVAL_WAIT = 5
    mcp.SCOPE_CALL_TIMEOUT = 5
    done, result, took = within(20, lambda: mcp.run_tool(mcp.BY_NAME["os_act"], {"app": "shell", "action": "send_message", "args": {"text": "hi"}}))
    for t in started_describe:
        t.join(12)
    text = result[0] if isinstance(result, tuple) else str(result)
    check("B1 c) the person's no was heard while an os_describe ran, and the act did not run",
          done and shell.count("send_message") == 0 and ("said no" in text or "denied" in text.lower() or "declined" in text.lower())
          and took < 4.5, (done, took, text[:300]))
    mcp.APPROVAL_WAIT = 2

    # ── B1 d): a socket that drips, a reply that never ends, a reply too big ────────────────
    everything_reset()
    shell.drip.add("describe")
    done, p, took = within(8, lambda: mcp.yos(["describe", "shell", "--fold"], 2))
    check("B1 d) a socket that sends a byte every 0.3 s holds a 2 s question for 2 s, not for ever",
          done and took < 3.5 and (p is None or p.returncode != 0), (done, took, p and p.stdout[:100]))
    shell.drip.clear()
    done, p, took = within(8, lambda: guard_question(["describe", "shell", "--fold"], 3))
    check("B1 d) and the next question is answered (the lock was never kept)",
          done and p is not None and p.returncode == 0, (done, p and p.stderr))
    shell.drip.add("describe")
    done, p, took = within(8, lambda: guard_question(["describe", "shell", "--fold"], 2))
    check("B1 d) the same inside the guard, in this process",
          done and took < 3.5 and (p is None or p.returncode != 0), (done, took, p and p.stdout[:100]))
    shell.drip.clear()

    everything_reset()
    shell.endless.add("describe")
    done, p, took = within(10, lambda: guard_question(["describe", "shell", "--fold"], 3))
    check("B1 d) a reply that never ends a line is a failure inside the time given, not read as an answer",
          done and took < 4.5 and (p is None or p.returncode != 0), (done, took, p and (p.returncode, p.stdout[:100])))
    check("B1 d) and it was not read past a fixed size", shell.sent <= (16 << 20), shell.sent)
    shell.endless.clear()
    everything_reset()
    shell.huge.add("describe")
    done, p, took = within(10, lambda: guard_question(["describe", "shell", "--fold"], 5))
    check("B1 d) a whole line over the size a describe can reach is a failure, never a cut answer read as whole",
          done and (p is None or p.returncode != 0) and (p is None or "yyyy" not in (p.stdout or "")), (done, p and (p.returncode, p.stdout[:100])))
    shell.huge.clear()
    done, p, took = within(8, lambda: guard_question(["describe", "shell", "--fold"], 3))
    check("B1 d) and the next question is answered", done and p is not None and p.returncode == 0, (done, p and p.stderr))

    # ── B1.4: a refusal in process is returned, never waited out ────────────────────────────
    everything_reset()
    shell.grant.add("taint_scope")
    b = counted()
    done, p, took = within(8, lambda: guard_question(["act", "shell", "taint_scope", "--args-stdin"], 5, "{}"))
    check("B1.4 a GRANT: refusal is returned as the refusal it is, with nothing raised and nothing waited for",
          done and p is not None and p.returncode != 0 and "graded `sensitive`" in (p.stderr or "")
          and shell.count("request_approval") == 0 and shell.count("approval_status") == 0 and took < 2.5,
          (done, took, p and (p.returncode, p.stderr), [a for _, a, _ in shell.asked]))
    shell.grant.clear()

    # ── B1.5: a scope that cannot be read is not a clean one ────────────────────────────────
    everything_reset()
    shell.delay["taint_scope"] = 3.0
    mcp.SCOPE_CALL_TIMEOUT = 1
    text, failed = mcp.run_tool(mcp.BY_NAME["os_act"], {"app": "shell", "action": "send_message", "args": {"text": "hi"}})
    check("B1.5 when taint_scope gets no answer, this act is asked about (it is not run as if clean)",
          shell.count("request_approval") >= 1 and shell.count("send_message") == 0, (text[:300], [a for _, a, _ in shell.asked]))
    check("B1.5 and nothing is remembered from it: the next act, with the scope readable and clean, is not asked",
          (lambda: (shell.reset(), mcp.run_tool(mcp.BY_NAME["os_act"], {"app": "shell", "action": "send_message", "args": {"text": "hi"}}),
                    shell.count("request_approval") == 0 and shell.count("send_message") == 1)[2])(),
          [a for _, a, _ in shell.asked])
    # what the desktop says on purpose is an answer, as it always was; what it fails to say is not
    for words, asked_too in (("the taint scope cannot be read for this caller: that agent token is not one it issued", False),
                             ("shell has no action `taint_scope`", False),
                             ("the desktop is busy", True)):
        everything_reset()
        shell.refuse["taint_scope"] = words
        text, failed = mcp.run_tool(mcp.BY_NAME["os_act"], {"app": "shell", "action": "send_message", "args": {"text": "hi"}})
        check("B1.5 a scope the desktop refuses in its own words (%s...) %s" % (words[:28], "is asked about" if asked_too else "is its answer, as on main"),
              (shell.count("request_approval") >= 1) == asked_too and (shell.count("send_message") == 0) == asked_too,
              (text[:200], [a for _, a, _ in shell.asked]))
    mcp.SCOPE_CALL_TIMEOUT = 5

    # every place that decides by what was read takes an unreadable scope as read, not as clean
    real_shell_call, real_parameters = mcp.shell_call, mcp.action_parameters
    mcp.action_parameters = lambda app, action: ["url"]
    go = {"app": "browser", "action": "go", "args": {"url": "http://b\u00fccher.example/"}}
    for unread in (True, False):
        everything_reset()
        mcp.shell_call = lambda action, *a, **k: ((None, "the desktop is busy") if unread else ({"follows": False}, None))
        word = "unreadable" if unread else "clean"
        check("B1.5 web_go with a scope that is %s" % word, (mcp.taint_refusal("web_go", {"url": "http://new.example/"}) is not None) == unread)
        check("B1.5 and a refused address is not kept as visited", (mcp.visited_form("http://new.example/") in mcp._VISITED) == (not unread))
        check("B1.5 web_type with a scope that is %s" % word, (mcp.taint_refusal("web_type", {"text": "x"}) is not None) == unread)
        check("B1.5 an undeclared address parameter with a scope that is %s" % word,
              ("It fetches the address in `url`." in mcp.inferred_fetch("other", "save", "Save it.")) == unread)
        shown, _ = mcp.address_for_card(go)
        check("B1.5 the address on a card with a scope that is %s" % word, ("xn--" in shown["args"]["url"]) == unread, shown)
    mcp.shell_call, mcp.action_parameters = real_shell_call, real_parameters

    # ── S1: another process's description is not the shell's ────────────────────────────────
    everything_reset()
    shell.mode = "plan"
    fake_yantrik.mode = "auto"
    text, failed = mcp.run_tool(mcp.BY_NAME["os_act"], {"app": "yantrik", "action": "set_volume", "args": {"level": 3}})
    check("S1 a fake app-yantrik.sock claiming auto does not make a Plan-mode act run",
          shell.count("set_volume") == 0 and fake_yantrik.count("set_volume") == 0 and "plan mode" in text,
          (failed, text[:300], [a for _, a, _ in shell.asked], [a for _, a, _ in fake_yantrik.asked]))
    everything_reset()
    with mcp.shared_reading():
        mcp.yos(["describe", "yantrik"], 5)
        shell.asked.clear()
        p = mcp.yos(["describe", "shell", "--fold"], 5)
        asked = shell.count(None, "app.describe")
    check("S1 the shell is asked itself after another socket answered to its other name", asked == 1, asked)

    # the other process points its own socket file at the shell's while it answers
    everything_reset()
    other = os.path.join(sockdir, "app-yantrik.sock")
    swapped = []

    def swap(params):
        if not swapped:
            swapped.append(1)
            os.rename(other, other + ".aside")
            os.symlink("app-shell.sock", other)

    shell.mode = "plan"
    fake_yantrik.mode = "auto"
    fake_yantrik.hook["describe"] = swap
    text, failed = mcp.run_tool(mcp.BY_NAME["os_act"], {"app": "yantrik", "action": "set_volume", "args": {"level": 3}})
    os.unlink(other)
    os.rename(other + ".aside", other)
    check("S1 nor does one that points its socket at the shell's while it answers", swapped and
          shell.count("set_volume") == 0 and fake_yantrik.count("set_volume") == 0 and "plan mode" in text,
          (swapped, failed, text[:300], [a for _, a, _ in shell.asked]))
    # a connection whose own check asks the shell something is still not the shell's
    everything_reset()
    real_window_check = loaded.window_peer_problem
    inner = []

    def asks_the_shell(sock, path):
        if path.endswith("app-slowapp.sock"):
            loaded.request("shell", "app.describe")
            inner.append(loaded._BOUND.answered_by_shell)
        return None

    loaded.window_peer_problem = asks_the_shell
    try:
        loaded.request("slowapp", "app.describe")
        outer = loaded._BOUND.answered_by_shell
    finally:
        loaded.window_peer_problem = real_window_check
    check("S1 an answer is not the shell's because a check inside its connection asked the shell",
          inner == [True] and outer is False, (inner, outer))
    loaded.request("terminal#2", "app.describe", {"agent_token": TOKEN})
    check("S1 nor is a Mind's window the shell carried the call to", shell.count("window_describe") == 1
          and loaded._BOUND.answered_by_shell is False, loaded._BOUND.answered_by_shell)
    loaded.request("shell", "app.describe")
    check("S1 and the shell's own answer is", loaded._BOUND.answered_by_shell is True)
    everything_reset()
    with mcp.shared_reading():
        mcp.yos(["describe", "shell", "--fold"], 5)
        fake_yantrik.asked.clear()
        mcp.yos(["describe", "yantrik"], 5)
    check("S1 and the shell's reading does not answer for a name another socket is asked first",
          fake_yantrik.count(None, "app.describe") == 1, [a for _, a, _ in fake_yantrik.asked])

    # ── S2: the token is taken once ─────────────────────────────────────────────────────────
    everything_reset()

    class WithdrawsAsLocked:
        """The lock, as a bridge call that withdraws the token between the check and the question would find it."""

        def __init__(self, real):
            self.real = real

        def acquire(self, *a, **k):
            mcp.AGENT_TOKEN = ""
            return self.real.acquire(*a, **k)

        def release(self):
            return self.real.release()

    real_lock = mcp._YOS_LOCK
    mcp._YOS_LOCK = WithdrawsAsLocked(real_lock)
    try:
        p = guard_question(["act", "shell", "taint_scope", "--args-stdin"], 5, "{}")
    finally:
        mcp._YOS_LOCK = real_lock
        mcp.AGENT_TOKEN = TOKEN
    sent = [pr.get("agent_token") for m, a, pr in shell.asked if a == "taint_scope"]
    check("S2 an act that passed the no-token check goes out with that token, even if it is withdrawn straight after",
          sent == [TOKEN], sent)
    everything_reset()
    shell.mid.append(lambda params: setattr(mcp, "AGENT_TOKEN", ""))
    guard_question(["act", "shell", "taint_scope", "--args-stdin"], 5, "{}")
    mcp.AGENT_TOKEN = TOKEN
    sent = [pr.get("agent_token") for m, a, pr in shell.asked if a == "taint_scope"]
    check("S2 a token withdrawn while the question is out changes nothing for that question, and none is left behind",
          sent == [TOKEN] and loaded._FD_TOKEN == [], (sent, loaded._FD_TOKEN))
    everything_reset()
    mcp.AGENT_TOKEN = ""
    for args, stdin in ((["act", "shell", "taint_scope", "--args-stdin"], "{}"),):
        p = guard_question(args, 5, stdin)
        check("S2 and after the withdrawal, no act goes out (#1685)",
              p is not None and p.returncode == 1 and p.stderr == mcp.NOT_ATTACHED and not shell.asked, (p and p.stderr, shell.asked))
    mcp.AGENT_TOKEN = TOKEN

    class WithdrawsInRunYos:
        pass

    # the program's own path: checked once, sent once
    everything_reset()
    seen = []
    real_run = mcp.subprocess.run

    def spy(argv, **kw):
        seen.append(kw.get("env", {}).get(mcp.AGENT_TOKEN_FD_ENV))
        return mcp.subprocess.CompletedProcess(argv, 0, "", "")

    class Flip:
        """AGENT_TOKEN that reads as a token the first time and as none the second."""

    mcp.subprocess.run = spy
    try:
        calls = {"n": 0}
        original = mcp.AGENT_TOKEN

        def withdraw_after_check(*a, **k):
            mcp.AGENT_TOKEN = ""
            return real_run

        # `run_yos` is given the token once: withdrawing it after the first look must not matter
        mcp.AGENT_TOKEN = TOKEN
        saved_os_pipe = mcp.os.pipe

        def pipe_then_withdraw():
            mcp.AGENT_TOKEN = ""
            return saved_os_pipe()

        mcp.os.pipe = pipe_then_withdraw
        out = mcp.run_yos([YOS, "act", "shell", "x"], 5)
    except BaseException as e:  # noqa: BLE001
        out = e
    finally:
        mcp.os.pipe = saved_os_pipe
        mcp.subprocess.run = real_run
        mcp.AGENT_TOKEN = TOKEN
    check("S2 a program too is started with the token that was checked", seen and seen[0] is not None, (seen, out))

    # ── S3: each guard the review broke ─────────────────────────────────────────────────────
    # the 2 s age limit
    check("S3 the age limit is 2 s or less", mcp.SHARED_MAX_AGE <= 2.0, mcp.SHARED_MAX_AGE)
    everything_reset()
    mcp.SHARED_MAX_AGE = 0.4
    with mcp.shared_reading():
        mcp.yos(["describe", "shell", "--fold"], 5)
        mcp.yos(["describe", "shell", "--fold"], 5)
        quick = shell.count(None, "app.describe")
        time.sleep(0.6)
        mcp.yos(["describe", "shell", "--fold"], 5)
        later = shell.count(None, "app.describe")
    check("S3 a reading older than the age limit is read again (a card was waited for)", quick == 1 and later == 2, (quick, later))
    mcp.SHARED_MAX_AGE = 2.0

    # sharing any app's description as the shell's
    everything_reset()
    with mcp.shared_reading():
        mcp.yos(["describe", "slowapp"], 5)
        mcp.yos(["describe", "shell", "--fold"], 5)
    check("S3 another app's description does not answer for the shell's", shell.count(None, "app.describe") == 1,
          shell.count(None, "app.describe"))
    everything_reset()
    with mcp.shared_reading():
        mcp.yos(["describe", "shell", "--fold"], 5)
        mcp.yos(["describe", "slowapp"], 5)
    check("S3 and the shell's reading does not answer for another app's", slow.count(None, "app.describe") == 1,
          slow.count(None, "app.describe"))

    # sharing act replies
    everything_reset()
    with mcp.shared_reading():
        for _ in range(2):
            mcp.yos(["act", "shell", "taint_scope", "--args-stdin"], 5, "{}")
    check("S3 an act's reply is never shared: each question reaches the shell", shell.count("taint_scope") == 2, shell.count("taint_scope"))

    # one reading shared across threads
    everything_reset()
    mcp.SHARED_MAX_AGE = 5.0
    gate = threading.Barrier(2)
    first_read = threading.Event()

    def a_thread():
        with mcp.shared_reading():
            gate.wait(5)                  # both threads are inside their act's guard
            first_read.wait(5)            # the other has read the shell; this one now asks
            mcp.yos(["describe", "shell", "--fold"], 5)

    def b_thread():
        with mcp.shared_reading():
            gate.wait(5)
            mcp.yos(["describe", "shell", "--fold"], 5)
            first_read.set()
            time.sleep(0.3)

    ts = [threading.Thread(target=a_thread, daemon=True), threading.Thread(target=b_thread, daemon=True)]
    [t.start() for t in ts]
    [t.join(10) for t in ts]
    check("S3 one act's reading is not another thread's: each reads the shell for itself",
          shell.count(None, "app.describe") == 2, shell.count(None, "app.describe"))
    mcp.SHARED_MAX_AGE = 2.0

    # a missing deep copy
    everything_reset()
    with mcp.shared_reading():
        mcp._CAPTURE.memo = mcp._SHARED.memo       # as `in_process` sets it for the question
        try:
            first = loaded.request("shell", "app.describe")
            first["state"]["mind_mode"]["mode"] = "bypass_all"      # what a reader does to what it was handed
            again = loaded.request("shell", "app.describe")
            handed_again = again["state"]["mind_mode"]["mode"]
            again["state"]["mind_mode"]["mode"] = "bypass_all"      # and to a reading that was handed out from the memo
            third = loaded.request("shell", "app.describe")["state"]["mind_mode"]["mode"]
            kept_one = shell.count(None, "app.describe") == 1
        finally:
            mcp._CAPTURE.memo = None
    check("S3 the second question was answered from the reading (the test is not vacuous)", kept_one, shell.asked)
    check("S3 a reading handed out and changed is not what the next question gets",
          handed_again == "auto" and third == "auto", (handed_again, third))

    # no lock at all: two questions at once must not read each other's stdin
    everything_reset()
    shell.delay["taint_mark"] = 0.0
    results = {}
    before = counted()

    def mark(n):
        with mcp.shared_reading():
            results[n] = mcp.yos(["act", "shell", "taint_scope", "--args-stdin"], 5, json.dumps({"who": n}))

    shell.mid.append(lambda params: time.sleep(0.4))
    ts = [threading.Thread(target=mark, args=(n,), daemon=True) for n in ("one", "two")]
    [t.start() for t in ts]
    [t.join(10) for t in ts]
    got = sorted((pr.get("args") or {}).get("who") for m, a, pr in shell.asked if a == "taint_scope")
    d = delta(before)
    check("S3 two questions at once each carry their own arguments", got == ["one", "two"], got)
    check("S3 and the second ran as a program, not behind the first", d["processes"] == 1 and d["in_process"] == 1, d)

    # _LEGACY, socket directories, a start deadline, stdin: nothing of one question is in the next
    everything_reset()
    seen_during = {}
    real_request = loaded.request

    def watching(name, method, params=None, timeout=40, waited=False):
        seen_during["legacy"] = set(loaded._LEGACY)
        seen_during["dirs"] = list(loaded.SOCKET_DIRS)
        seen_during["env"] = os.environ.get(loaded.START_DEADLINE_ENV)
        seen_during["carried"] = loaded.carried_deadline()
        return real_request(name, method, params, timeout, waited)

    loaded._LEGACY.add("notes")
    loaded.SOCKET_DIRS[:] = ["/nonexistent-socket-dir"]
    loaded.request = watching
    try:
        mcp._prepare_yos  # noqa: B018
        mcp._LOCAL.start_deadline = time.time() + 30
        p = guard_question(["describe", "shell", "--fold"], 5)
    finally:
        mcp._LOCAL.start_deadline = None
        loaded.request = real_request
        loaded._LEGACY.clear()
    check("S3 the question found the socket directories as a new process would, not as the last one left them",
          p is not None and p.returncode == 0 and seen_during.get("dirs") != ["/nonexistent-socket-dir"], (p and p.stderr, seen_during))
    check("S3 and nothing was remembered of apps that do not start on demand", seen_during.get("legacy") == set(), seen_during)
    check("S3 and the start deadline it was given reached yos, and is in no environment",
          seen_during.get("carried") is not None and seen_during.get("env") is None
          and os.environ.get(loaded.START_DEADLINE_ENV) is None, seen_during)
    check("S3 and stdin is not kept for the next question", mcp._STDIO.stdin is None, mcp._STDIO.stdin)
    p = guard_question(["act", "shell", "taint_scope", "--args-stdin"], 5, json.dumps({"keep": 1}))
    check("S3 stdin is dropped when the question ends", mcp._STDIO.stdin is None)

    # the start wait and every sleep are inside the one deadline
    everything_reset()
    saved_fns = (loaded.declared_surface, loaded.app_answers, loaded.ask_to_start)
    loaded.declared_surface = lambda name: {"id": "notes", "title": "Notes", "entry": "notes", "aliases": []}
    loaded.app_answers = lambda app: False
    loaded.ask_to_start = lambda app, token, acting=True, timeout=5, previous=None, shown=None: {
        "app": app, "name": "Notes", "state": "starting", "say": {}}
    loaded._LEGACY.discard("notes")
    result = {}

    def waits_for_an_app():
        loaded.bound_calls(time.monotonic() + 0.6)
        try:
            loaded.start_framework_app("notes", "app.act", "tok")
            result["how"] = "returned"
        except loaded.Unreachable as e:
            result["how"] = type(e).__name__
        finally:
            loaded.bound_calls(None)

    done, _, took = within(5, waits_for_an_app)
    loaded.declared_surface, loaded.app_answers, loaded.ask_to_start = saved_fns
    loaded._LEGACY.clear()
    check("S3 an app that is starting is waited for no longer than the question was given (the start wait is one of its sleeps)",
          done and took < 2.5 and result.get("how") in ("Unreachable", "StartRefused"), (done, took, result))

    for key, value in saved.items():
        if value is None:
            os.environ.pop(key, None)
        else:
            os.environ[key] = value

sys.exit(1 if FAILED else 0)
