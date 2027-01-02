#!/usr/bin/env python3
"""Self-test for `yos`: the real script, against fake sockets.

    python3 deploy/yantrik-os/yos-selftest.py

`yos` is a JSON-RPC client over unix sockets and nothing else, so the desktop can be faked by
being one: this puts a socket called `app-shell.sock` in a scratch runtime directory, answers
`app.act` from it, and imports the real `yos` with `XDG_RUNTIME_DIR` pointing at that directory.
Nothing here touches a real machine, a window or the shell.

Linux only (AF_UNIX); WSL is fine. It takes a couple of seconds.

What it is checking, in one line each:

  * `yos perception` on a machine where the service has never been started asks the shell to
    start it, with exactly the action and arguments the shell's control surface publishes, and
    then reads the feed — the defect this file was written for, where "on demand" was a caption
    on a process nothing anywhere ever ran and every os_perception answered "no socket";
  * a service that is already answering is not started a second time, so a privileged
    perception-service is found rather than shadowed;
  * a source that could not start is reported whatever the count asked for, because those
    notices are the oldest observations in the run and a limit would slice them off the end —
    leaving a reader to take a quiet feed for a quiet machine;
  * with no desktop to ask, the answer is a plain sentence and exit 0 — not a traceback and not
    the "failed (exit 1)" that a mind used to be handed for a perfectly good question;
  * `ensure_service`, which the notify path uses, still ends the command when the service
    will not come up;
  * `yos act` sends each argument as the type the app declared for it — `dismiss id=67`
    reaches the service as the string "67", because that action publishes `id: string`, while
    `add_event duration_min=30` still arrives as the number 30;
  * and when an app refuses an action for want of a grant — `sensitive` in `ask` mode, which
    the app's own dispatch refuses on every door since issue #116 — `yos act` asks the shell
    for the person's Allow, says so, waits, and acts again carrying the grant; a denial and an
    unanswered card are plain sentences, `--no-ask` hands the refusal back, and `--grant`
    carries one already held;
  * the same path for a service that answers `app.act` itself: `yos act system-monitor
    kill_process` with the window shut reaches the service, which refuses a `dangerous` act in
    `ask` mode with the same sentence since issue #153, and `yos` asks and acts again there;
  * an agent's token — `--agent-token`, `YANTRIK_AGENT_TOKEN`, or an `agent_token=` argument —
    rides beside the arguments on `app.act` and never among them, so the approval card it may
    raise is asked for with the arguments alone; and an act told to `wait` is given longer than
    its wait;
  * `yos check` passes a fake surface that keeps docs/surface-protocol.md, runs none of its
    handlers doing it, and names only its safe, recoverable action in a probe; it fails a surface
    that keeps nothing on each thing it breaks, and sends it nothing that names a real action;
  * the describe schema `yos check` carries is docs/schema/describe.schema.json, the envelopes the
    Rust builders make (surface-vectors.json) match both schemas, and the revision, the phrase
    list and every revision the spec quotes are the gate's;
  * an app that declares a surface in its `.desktop` file is found while it is closed: the keys
    are read as the shell reads them, an alias or the app's name reaches its socket without the
    shell's link, a closed one is named as closed with how to open it, and `yos ls` lists it as
    `(closed)` with what it is for — from the shell's listing, or from the files when no desktop
    answers;
  * a socket that answers but not `app.describe` — the harness host, the store behind an app —
    is named nowhere in `yos ls` (only under `--all`, as the desktop's own), so no mind is invited
    to describe it (#190); describing it anyway says what it is, and the store behind a closed app
    says the app is closed and how to open it;
  * `yos` writes nothing to `app-shell.sock` unless a `yantrik-ui` binary is what listens there;
  * the socket-directory chain is the transport's, in its order;
  * and a describe state carrying the shell's large `agents` and `catalog` lists is printed in
    the fixed order — the small, high-value fields first, with `clock` inside the first bytes a
    length-clipped reader keeps, and the large lists last (#319).
"""

import contextlib
import importlib.util
import io
import json
import os
import pathlib
import re
import shutil
import socket
import sys
import tempfile
import threading
from importlib.machinery import SourceFileLoader

HERE = pathlib.Path(__file__).resolve().parent
SOURCE = HERE / "yos"

FAILURES = []


def check(label, condition, detail=""):
    if condition:
        print("  ok    %s" % label)
    else:
        # `str`, like the MCP bridge's own selftest: a check handed the dict it was comparing
        # used to die here with a TypeError instead of printing what it saw, which turns a
        # readable failure into a traceback in the middle of the run.
        print("  FAIL  %s%s" % (label, ("\n        " + str(detail)) if detail else ""))
        FAILURES.append(label)


class FakeService(threading.Thread):
    """One socket that answers one line at a time, and records what it was asked.

    A connection that sends nothing is the liveness probe `yos` uses to decide whether anything
    is behind a socket at all — so it is accepted and dropped rather than treated as an error.
    """

    daemon = True

    def __init__(self, path, reply):
        super().__init__()
        self.path = str(path)
        self.reply = reply
        self.calls = []
        self.listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.listener.bind(self.path)
        self.listener.listen(8)
        self.stopping = False

    def run(self):
        while not self.stopping:
            try:
                conn, _ = self.listener.accept()
            except OSError:
                return
            with conn:
                conn.settimeout(2)
                buf = b""
                try:
                    while not buf.endswith(b"\n"):
                        chunk = conn.recv(1 << 16)
                        if not chunk:
                            break
                        buf += chunk
                except OSError:
                    continue
                if not buf.strip():
                    continue  # the liveness probe
                asked = json.loads(buf)
                self.calls.append(asked)
                answer = self.reply(self, asked)
                if answer is None:
                    continue
                # A reply of `{"__error__": {...}}` is a JSON-RPC error — how an app's dispatch
                # refuses, and what `yos act` has to be able to read past.
                if isinstance(answer, dict) and set(answer) == {"__error__"}:
                    conn.sendall((json.dumps({"jsonrpc": "2.0", "id": asked.get("id"),
                                              "error": answer["__error__"]}) + "\n").encode())
                    continue
                conn.sendall((json.dumps({"jsonrpc": "2.0", "id": asked.get("id"),
                                          "result": answer}) + "\n").encode())

    def close(self):
        self.stopping = True
        self.listener.close()
        with contextlib.suppress(OSError):
            os.unlink(self.path)


PAGE = {
    # What a session-started perception-service actually answers with: it has no CAP_NET_ADMIN
    # and no CAP_SYS_ADMIN, so it comes up on PSI alone and says which sources it had to do
    # without, at the salience it gives a source going blind.
    "observations": [
        {"kind": {"type": "source_failed", "source": "processes",
                  "reason": "bind: needs CAP_NET_ADMIN"},
         "salience": 1.0, "summary": "perception cannot use its processes source: "
                                     "bind: needs CAP_NET_ADMIN"},
        {"kind": {"type": "source_failed", "source": "files",
                  "reason": "fanotify_init: needs CAP_SYS_ADMIN"},
         "salience": 1.0, "summary": "perception cannot use its files source: "
                                     "fanotify_init: needs CAP_SYS_ADMIN"},
        {"kind": {"type": "pressure", "resource": "io", "stalled_pct_10s": 71.6},
         "salience": 0.8, "summary": "io stalled 72% of the last 10s"},
    ],
    "next_seq": 3,
    "missed": 0,
}

# Two surfaces as they really publish themselves, because the types in here are the whole point:
# the notification ids on a live machine are a decimal counter rendered as a string, and the
# calendar is where a number and a flag genuinely are a number and a flag.
NOTIFICATIONS = {
    "app": "notifications",
    "summary": "Notifications — 2 showing, 1 unread",
    "state": {"count": 2, "unread": 1},
    "revision": "dd6f0b179da77956",
    "actions": [
        {"name": "dismiss", "description": "Dismiss one notification by id",
         "permission": "standard", "settles": "on return",
         "parameters": {"type": "object", "required": ["id"], "properties": {
             "id": {"type": "string",
                    "description": "The notification id, as shown in the list"}}}},
        {"name": "mark_read", "description": "Clear the unread badge",
         "permission": "standard", "settles": "on return",
         "parameters": {"type": "object", "required": [], "properties": {
             "id": {"type": "string", "description": "One notification, or omit for all"}}}},
    ],
}

CALENDAR = {
    "app": "calendar",
    "summary": "Calendar — September 2026",
    "state": {"showing": "September 2026"},
    "revision": "1234567890123456",
    "actions": [
        {"name": "add_event", "description": "Put something on the calendar",
         "permission": "standard", "settles": "on return",
         "parameters": {"type": "object", "required": ["title", "date"], "properties": {
             "title": {"type": "string", "description": ""},
             "date": {"type": "string", "description": "YYYY-MM-DD"},
             "duration_min": {"type": "number", "description": "How long it runs, in minutes"},
             "all_day": {"type": "boolean", "description": "A whole day rather than a time"}}}},
    ],
}


def load_yos(runtime_dir):
    """The real `yos`, with its socket directory pointed at the scratch one.

    `SOCKET_DIRS` is built at import time from `XDG_RUNTIME_DIR`, and it also lists
    `/run/yantrik` — which on a developer's machine may hold a real perception socket. Replacing
    the list outright is what makes this test say the same thing everywhere.
    """
    os.environ["XDG_RUNTIME_DIR"] = str(runtime_dir)
    loader = SourceFileLoader("yos_under_test", str(SOURCE))
    spec = importlib.util.spec_from_loader("yos_under_test", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    module.SOCKET_DIRS = [str(pathlib.Path(runtime_dir) / "yantrik")]
    # The fake shell below is served by this very process, so the kernel names this Python as the
    # process behind `app-shell.sock`. `yos` refuses to talk to anything but a `yantrik-ui` binary
    # there; this test's own interpreter is added to what it accepts, and the refusal itself is
    # checked on its own, with the real list, further down.
    module.SHELL_BINARIES = ("yantrik-ui", os.path.basename(os.readlink("/proc/self/exe")))
    return module


def fnv(summary, state):
    """`View::revision()` written out a second time, so a fake surface can publish a revision that
    was not computed by the function under test."""
    h = 0xCBF29CE484222325
    text = json.dumps(state, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    for byte in summary.encode("utf-8") + b"\x00" + text.encode("utf-8"):
        h = ((h ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return "%016x" % h


class ProtocolSurface:
    """A surface that keeps docs/surface-protocol.md: the dispatch's checks in the dispatch's
    order and words, and a record of every handler that ran — which `yos check` must leave empty.
    """

    ACTIONS = [
        {"name": "greet", "description": "Say hello to someone", "permission": "safe",
         "settles": "on return",
         "parameters": {"type": "object", "required": ["name"], "properties": {
             "loud": {"type": "boolean", "description": "Shout it"},
             "name": {"type": "string", "description": "Who to greet"}}}},
        {"name": "wipe", "description": "Delete every greeting. It is not recoverable.",
         "permission": "standard", "settles": "on return",
         "parameters": {"type": "object", "required": [], "properties": {}}},
        {"name": "render", "description": "Render the greetings to a file",
         "permission": "sensitive", "settles": "later",
         "parameters": {"type": "object", "required": ["out"], "properties": {
             "out": {"type": "string", "description": "Where to write"}}}},
    ]

    def __init__(self):
        self.ran = []
        self.summary, self.state = "Hello — 2 greetings", {"greetings": 2, "last": "Ada"}

    def describe(self):
        return {"protocol": 1, "app": "hello", "summary": self.summary, "state": self.state,
                "revision": fnv(self.summary, self.state), "actions": self.ACTIONS}

    def reply(self, _svc, asked):
        refuse = lambda message, code=-32602: {"__error__": {"code": code, "message": message}}
        if asked["method"] == "rpc.ping":
            return "pong"
        if asked["method"] == "app.describe":
            return self.describe()
        if asked["method"] != "app.act":
            return refuse("unknown method `%s`; this app serves app.describe, app.act"
                          % asked["method"], -32601)
        params = asked.get("params") or {}
        name = (params.get("action") or "").strip()
        args = params.get("args") or {}
        if not name:
            return refuse("act needs a non-empty `action`")
        spec = next((a for a in self.ACTIONS if a["name"] == name), None)
        if spec is None:
            return refuse("unknown action `%s`; this app offers: %s"
                          % (name, ", ".join(a["name"] for a in self.ACTIONS)))
        declared = list(spec["parameters"]["properties"])
        for p in spec["parameters"]["required"]:
            if p not in args:
                return refuse("`%s` needs argument `%s`" % (name, p))
        for key in sorted(args):
            if key not in declared:
                return refuse(("`%s` has no argument `%s`; it takes: %s"
                               % (name, key, ", ".join(declared))) if declared else
                              "`%s` takes no arguments, but `%s` was given" % (name, key))
        kinds = {"string": (str, "a string"), "boolean": (bool, "a boolean")}
        arrived = lambda v: ("a boolean" if isinstance(v, bool) else "a number"
                             if isinstance(v, (int, float)) else "a string"
                             if isinstance(v, str) else "an object")
        for p, pspec in spec["parameters"]["properties"].items():
            kind, wanted = kinds[pspec["type"]]
            value = args.get(p)
            if value is not None and not (isinstance(value, kind)
                                          and (kind is bool or not isinstance(value, bool))):
                return refuse("`%s` argument `%s` must be %s, and %s arrived"
                              % (name, p, wanted, arrived(value)))
        current = fnv(self.summary, self.state)
        if params.get("expect_revision") not in (None, current):
            return refuse("STALE: this app is at revision %s and you acted on %s. It now reports: "
                          "%s. Read it again before deciding."
                          % (current, params["expect_revision"], self.summary))
        self.ran.append((name, args))
        return {"app": "hello", "action_id": "app-hello#1", "accepted": True, "settled": True,
                "result": {}, "revision": current, "summary": self.summary, "state": self.state}


# A surface that keeps nothing: no `protocol`, a grade off the ladder, a parameter typed as
# nothing JSON Schema has, a password among the arguments, a revision that is not the hash, and an
# unknown-action refusal in a service's own words — as the three services that answer `app.act`
# themselves still do (their dispatch moves onto the shared one in the SDK's piece B).
BROKEN = {
    "app": "broken", "summary": "Broken", "state": {"x": 1}, "revision": "0000000000000000",
    "actions": [
        {"name": "connect", "description": "Join a network", "permission": "standard",
         "settles": "later",
         "parameters": {"type": "object", "required": ["ssid"], "properties": {
             "ssid": {"type": "string", "description": ""},
             "password": {"type": "string", "description": ""}}}},
        {"name": "nuke", "description": "Everything", "permission": "catastrophic",
         "settles": "on return", "parameters": {"type": "object", "required": [], "properties": {
             "how": {"type": "list", "description": ""}}}},
    ],
}


def run(fn):
    """Call `fn`, returning (stdout, stderr, exit code or None)."""
    out, err = io.StringIO(), io.StringIO()
    code = None
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        try:
            fn()
        except SystemExit as e:
            code = e.code if e.code is not None else 0
    return out.getvalue(), err.getvalue(), code




class FakeClock:
    """Time that moves only when `yos` waits, so a 15 s bound costs nothing, and a hook that fires
    when the clock passes a moment: the app coming up exactly when the test says."""

    def __init__(self):
        self.now = 1000.0
        self.hooks = []

    def time(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds
        for at, hook in list(self.hooks):
            if self.now >= at:
                self.hooks.remove((at, hook))
                hook()


APP_DESKTOP = ("[Desktop Entry]\nType=Application\nName=Notes\nExec=/opt/yantrik/bin/yantrik-notes\n"
               "X-Yantrik-Surface=notes\nX-Yantrik-Purpose=notes\n")


def check_shell_screens():
    """The shell's own screens have no socket and are never "not running" (#1033): a Mind told
    "open it first" did, and the open switched the person's screen."""
    print("describe of the shell's own screens")
    tmp = tempfile.mkdtemp(prefix="yos-screens-")
    (pathlib.Path(tmp) / "yantrik").mkdir(parents=True)
    saved_env = os.environ.get("XDG_RUNTIME_DIR")
    try:
        yos = load_yos(tmp)
        for name in yos.SHELL_SCREENS:
            try:
                yos.request(name, "app.describe", {}, waited=True)
                said = "answered"
            except yos.Unreachable as e:
                said = str(e)
            check("%s is part of the shell" % name, "shell" in said, said)
            check("%s is not called not running" % name,
                  "not running" not in said and "open it first" not in said.lower()
                  and "open_app" not in said, said)
        check("files points at the shell's files_* actions",
              "files_*" in yos.shell_screen_text("files") and "os_describe shell" in yos.shell_screen_text("files"))
        check("an app is not taken for a screen", yos.shell_screen_text("notes") is None)
    finally:
        if saved_env is None:
            os.environ.pop("XDG_RUNTIME_DIR", None)
        else:
            os.environ["XDG_RUNTIME_DIR"] = saved_env
        shutil.rmtree(tmp, ignore_errors=True)


def check_on_demand_apps():
    """An agent's act or describe on a framework app that is not running (design #978, step 1): the
    shell is asked to start it with no window, an act WAITS for it (at most 15 s) and then runs
    exactly once, and one that cannot run in time is dropped and never replayed. The sentences are
    the shell's (`say`), pinned here word for word as `yantrik_shell_core::framework` pins them."""
    tmp = tempfile.mkdtemp(prefix="yos-ondemand-")
    sockets = pathlib.Path(tmp) / "yantrik"
    sockets.mkdir(parents=True)
    apps = pathlib.Path(tmp) / "applications"
    apps.mkdir()
    (apps / "yantrik-notes.desktop").write_text(APP_DESKTOP)
    saved_env = os.environ.get("XDG_RUNTIME_DIR")
    yos = load_yos(tmp)
    yos.application_dirs = lambda: [str(apps)]
    services = []
    asked_to_start = []
    state = {"answer": "starting"}
    ACT_STARTING = "Notes is starting; nothing was done — send it again in a moment."
    ACT_FAILED = "Notes could not be started (it ended with exit status: 1); nothing was done."
    DESCRIBE_STARTING = "Notes is starting; ask again in a moment."
    DESCRIBE_FAILED = "Notes is not running: the desktop could not start it (it ended with exit status: 1)."
    say = {"act_starting": ACT_STARTING, "act_failed": ACT_FAILED,
           "describe_starting": DESCRIBE_STARTING, "describe_failed": DESCRIBE_FAILED}

    def shell_reply(_svc, asked):
        params = asked.get("params") or {}
        if asked["method"] == "app.act" and params.get("action") == "start_app":
            asked_to_start.append(params)
            name = (params.get("args") or {}).get("name")
            if name != "notes":
                return {"accepted": True, "settled": True, "result": {"state": "not_on_demand"}}
            return {"accepted": True, "settled": True,
                    "result": {"app": "notes", "name": "Notes", "state": state["answer"], "say": say}}
        return {"accepted": True, "settled": True}

    app_calls = []

    def app_reply(_svc, asked):
        app_calls.append(asked)
        if asked["method"] == "app.describe":
            return {"protocol": 1, "app": "notes", "summary": "Notes - 1 note", "state": {"notes": 1},
                    "revision": fnv("Notes - 1 note", {"notes": 1}), "actions": []}
        return {"app": "notes", "action_id": "app-notes#1", "accepted": True, "settled": True,
                "result": {}, "revision": "r", "summary": "done", "state": {}}

    def bring_up():
        svc = FakeService(sockets / "app-notes.sock", app_reply)
        svc.start()
        services.append(svc)

    def take_down():
        for svc in list(services):
            if svc.path.endswith("app-notes.sock"):
                svc.close()
                services.remove(svc)

    def acts():
        return [c for c in app_calls if c["method"] == "app.act"]

    shell = FakeService(sockets / "app-shell.sock", shell_reply)
    shell.start()
    services.append(shell)
    try:
        print("an act on an app that is not running waits for the start, then runs once (#978)")
        clock = FakeClock()
        yos.time = clock
        clock.hooks.append((clock.now + 3.0, bring_up))
        out, err, code = run(lambda: yos.cmd_act(["notes", "add_note", "title=x", "--agent-token", "tok"]))
        check("the shell was asked to start Notes, with the token beside the arguments",
              asked_to_start and asked_to_start[0] == {"action": "start_app", "args": {"name": "notes"},
                                                       "agent_token": "tok"},
              json.dumps(asked_to_start))
        check("the act reached the app exactly once", len(acts()) == 1, "%d acts" % len(acts()))
        check("and the call did not fail", code is None, "stderr=%r exit=%r" % (err, code))
        check("having waited for the start and not for the bound", clock.now - 1000.0 < 5.0, clock.now - 1000.0)

        print("a second act, with the app answering, asks nothing")
        asked_to_start.clear()
        run(lambda: yos.cmd_act(["notes", "add_note", "title=y", "--agent-token", "tok"]))
        check("the shell was not asked again", asked_to_start == [], json.dumps(asked_to_start))

        print("a describe on an app that is not running starts it and answers from it")
        take_down()
        app_calls.clear()
        clock = FakeClock()
        yos.time = clock
        clock.hooks.append((clock.now + 1.0, bring_up))
        out, err, code = run(lambda: yos.cmd_describe(["notes"]))
        check("the describe was answered by the app", "Notes - 1 note" in out and code is None,
              "out=%r err=%r exit=%r" % (out, err, code))

        print("a start that is not finished by the bound drops the act, and it is never replayed")
        take_down()
        app_calls.clear()
        asked_to_start.clear()
        clock = FakeClock()
        yos.time = clock
        out, err, code = run(lambda: yos.cmd_act(["notes", "add_note", "title=z", "--agent-token", "tok"]))
        check("it ends with the starting code", code == yos.EX_STARTING, "exit=%r" % (code,))
        check("and says, word for word, that nothing was done",
              err == "yos: " + ACT_STARTING + "\n", repr(err))
        check("at the bound and not before or long after", 14.9 < clock.now - 1000.0 < 16.5, clock.now - 1000.0)
        bring_up()
        check("the app that came up afterwards was never sent the act", acts() == [], json.dumps(app_calls))
        take_down()

        print("an app that becomes ready just after the bound is still not called")
        app_calls.clear()
        clock = FakeClock()
        yos.time = clock
        clock.hooks.append((clock.now + yos.START_BOUND + 0.05, bring_up))
        out, err, code = run(lambda: yos.cmd_act(["notes", "add_note", "title=late", "--agent-token", "tok"]))
        check("the act answered that nothing was done", code == yos.EX_STARTING and ACT_STARTING in err,
              "exit=%r err=%r" % (code, err))
        clock.sleep(1.0)
        check("and it was not sent to the app that came up after", acts() == [], json.dumps(app_calls))
        take_down()

        print("a describe while the app is starting says so, and never that it is not running")
        clock = FakeClock()
        yos.time = clock
        out, err, code = run(lambda: yos.cmd_describe(["notes"]))
        check("exactly the sentence", err == "yos: " + DESCRIBE_STARTING + "\n" and code == yos.EX_STARTING,
              "exit=%r err=%r" % (code, err))
        check("which has the stable part and not the failure's words",
              "is starting; ask again" in err and "not running" not in err and "open it" not in err.lower(), err)

        print("a start that failed: the act says nothing was done, the describe says not running")
        state["answer"] = "failed"
        clock = FakeClock()
        yos.time = clock
        out, err, code = run(lambda: yos.cmd_act(["notes", "add_note", "title=f", "--agent-token", "tok"]))
        check("the act: its own sentence, with nothing was done",
              code == yos.EX_NOT_STARTED and err == "yos: " + ACT_FAILED + "\n" and "nothing was done" in err,
              "exit=%r err=%r" % (code, err))
        check("without waiting for the bound", clock.now - 1000.0 < 1.0, clock.now - 1000.0)
        out, err, code = run(lambda: yos.cmd_describe(["notes"]))
        check("the describe: not running, and why",
              code == yos.EX_NOT_STARTED and err == "yos: " + DESCRIBE_FAILED + "\n", "exit=%r err=%r" % (code, err))
        check("and no call reached the app", app_calls == [], json.dumps(app_calls))
        state["answer"] = "starting"


        print("a describe does not wait out a start: it answers within a second or two (#978 M3)")
        take_down()
        app_calls.clear()
        clock = FakeClock()
        yos.time = clock
        out, err, code = run(lambda: yos.cmd_describe(["notes"]))
        check("the contract phrase, unchanged", err == "yos: " + DESCRIBE_STARTING + "\n", repr(err))
        check("after about a second and a half, not the act's fifteen",
              1.0 < clock.now - 1000.0 < 2.5, clock.now - 1000.0)

        print("an act that has waited already is not given another fifteen seconds (#978 L1)")
        clock = FakeClock()
        yos.time = clock
        os.environ["YOS_START_DEADLINE"] = repr(clock.now + 4.0)
        try:
            out, err, code = run(lambda: yos.cmd_act(["notes", "add_note", "title=d", "--agent-token", "tok"]))
        finally:
            del os.environ["YOS_START_DEADLINE"]
        check("it ends at the deadline it was handed, with the act's sentence",
              code == yos.EX_STARTING and err == "yos: " + ACT_STARTING + "\n" and clock.now - 1000.0 < 6.0,
              "exit=%r err=%r after %.1f" % (code, err, clock.now - 1000.0))

        print("the shell is not asked again and again while an act waits (#978 L2)")
        asked_to_start.clear()
        clock = FakeClock()
        yos.time = clock
        run(lambda: yos.cmd_act(["notes", "add_note", "title=e", "--agent-token", "tok"]))
        check("once to begin, once after two seconds, once at the bound", len(asked_to_start) == 3,
              "asked %d times" % len(asked_to_start))

        print("an app that does not start on demand keeps the words that say to open it; a Yantrik app never does (#978 L6)")
        check("the shell said Notes starts on demand, so it is not one of the legacy apps", "notes" not in yos._LEGACY,
              sorted(yos._LEGACY))
        text = yos.closed_text("notes", {"id": "notes", "purpose": ""})
        check("a Yantrik app is not, and is not sent to open_app", "open_app" not in text and "Open it first" not in text, text)

        print("an app the shell says does not start on demand is carried on as before")
        (apps / "other.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Other\nExec=other\nX-Yantrik-Surface=other\n")
        asked_to_start.clear()
        clock = FakeClock()
        yos.time = clock
        out, err, code = run(lambda: yos.cmd_describe(["other"]))
        check("the shell was asked, and the old words stand",
              asked_to_start and "closed" in err and code == 1, "exit=%r err=%r" % (code, err))
        asked_to_start.clear()
        run(lambda: yos.cmd_describe(["other"]))
        check("and is not asked again", asked_to_start == [], json.dumps(asked_to_start))
        out, err, code = run(lambda: yos.cmd_describe(["other"]))
        check("a legacy app, which the shell said does not start on demand, is told to open it",
              "Open it first" in err, err)
    finally:
        for svc in services:
            svc.close()
        if saved_env is None:
            os.environ.pop("XDG_RUNTIME_DIR", None)
        else:
            os.environ["XDG_RUNTIME_DIR"] = saved_env
        shutil.rmtree(tmp, ignore_errors=True)




def check_busy_shell():
    """A shell that accepts and never answers (its UI thread is busy) is busy, not gone: the
    contract sentences survive, and no raw timeout escapes (#978 review, L3)."""
    tmp = tempfile.mkdtemp(prefix="yos-busy-")
    sockets = pathlib.Path(tmp) / "yantrik"
    sockets.mkdir(parents=True)
    apps = pathlib.Path(tmp) / "applications"
    apps.mkdir()
    (apps / "yantrik-notes.desktop").write_text(APP_DESKTOP)
    saved_env = os.environ.get("XDG_RUNTIME_DIR")
    yos = load_yos(tmp)
    yos.application_dirs = lambda: [str(apps)]
    held = []
    listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    listener.bind(str(sockets / "app-shell.sock"))
    listener.listen(8)

    def accept_and_say_nothing():
        while True:
            try:
                conn, _ = listener.accept()
            except OSError:
                return
            held.append(conn)

    threading.Thread(target=accept_and_say_nothing, daemon=True).start()
    try:
        print("a shell too busy to answer start_app: the sentences hold (#978 L3)")
        out, err, code = run(lambda: yos.cmd_describe(["notes"]))
        check("a describe says the app is starting, exactly",
              code == yos.EX_STARTING and err == "yos: Notes is starting; ask again in a moment.\n",
              "exit=%r err=%r" % (code, err))
        out, err, code = run(lambda: yos.cmd_act(["notes", "add_note", "title=x", "--agent-token", "tok"]))
        check("an act says nothing was done, exactly, and no timeout escapes",
              code == yos.EX_STARTING
              and err == "yos: Notes is starting; nothing was done — send it again in a moment.\n"
              and "Timeout" not in err and "Traceback" not in err,
              "exit=%r err=%r" % (code, err))
        previous = {"app": "notes", "name": "Notes", "state": "starting"}
        check("a later ask that finds it busy keeps what the shell said before",
              yos.ask_to_start("notes", "tok", True, timeout=0.2, previous=previous) is previous, None)
    finally:
        listener.close()
        for conn in held:
            conn.close()
        if saved_env is None:
            os.environ.pop("XDG_RUNTIME_DIR", None)
        else:
            os.environ["XDG_RUNTIME_DIR"] = saved_env
        shutil.rmtree(tmp, ignore_errors=True)


def check_send_mail():
    """`yos send-mail` (#1348): the request reaches the email SERVICE even when the Email APP's
    socket of the same name is up (found on VM 541: it went to `app-email.sock`, which answers
    "unknown method"), the card is asked from here when no id came, and `yos act shell send_mail`
    is refused before any card."""
    tmp = tempfile.mkdtemp(prefix="yos-mail-")
    sockets = pathlib.Path(tmp) / "yantrik"
    sockets.mkdir(parents=True)
    saved = {k: os.environ.pop(k, None) for k in ("YANTRIK_AGENT_TOKEN", "YANTRIK_AGENT_TOKEN_FD", "XDG_RUNTIME_DIR")}
    yos = load_yos(tmp)
    yos.APPROVAL_POLL, yos.APPROVAL_WAIT = 0.02, 2
    vectors = json.load(open(HERE / "mail-card-vectors.json", encoding="utf-8"))
    answers = {"first": {"request_id": "appr-9", "status": "pending"}, "status": "granted"}

    def shell_reply(_svc, asked):
        params = asked.get("params") or {}
        action = params.get("action")
        if action == "request_approval":
            return {"result": answers["first"]}
        if action == "approval_status":
            return {"result": {"status": answers["status"]}}
        return {"result": {}}

    def app_reply(_svc, asked):
        # What the Email app (`yantrik-email --service`) really answers to a method of the service.
        return {"__error__": {"code": -32601, "message": "unknown method '%s'; this app serves app.describe, app.act" % asked["method"]}}

    shell = FakeService(sockets / "app-shell.sock", shell_reply)
    app = FakeService(sockets / "app-email.sock", app_reply)
    service = FakeService(sockets / "email.sock", lambda _s, _a: {"sent": True})
    for svc in (shell, app, service):
        svc.start()
    mail = dict(vectors["cards"][0]["mail"])
    stdin = sys.stdin

    def send(payload):
        sys.stdin = io.StringIO(json.dumps(payload))
        try:
            return run(lambda: yos.cmd_send_mail([]))
        finally:
            sys.stdin = stdin

    def asked(svc, method):
        return [c for c in svc.calls if c.get("method") == method]

    try:
        print("yos send-mail: the service, not the app, with the id the caller already holds")
        out, err, code = send(dict(mail, approval_id="appr-1"))
        sent = asked(service, "email.send_asked")
        check("it answers sent and exits 0", out.strip() == "sent" and code is None, (out, err, code))
        check("the request arrived at email.sock, once", len(sent) == 1, service.calls)
        check("the Email app's socket was never asked for it", not app.calls, app.calls)
        check("the id rode in the params, unspent here", sent and sent[0]["params"]["approval_id"] == "appr-1")
        check("the shell was not asked anything", not shell.calls, shell.calls)

        print("yos send-mail with no id: the card is raised here, the person allows, the id goes on")
        service.calls.clear(); shell.calls.clear()
        out, err, code = send(mail)
        card = [c for c in shell.calls if c["params"].get("action") == "request_approval"]
        check("one card was asked for", len(card) == 1, shell.calls)
        check("it is the mail's card, byte for byte", card and card[0]["params"]["args"]["args_json"] == yos.mail_card(mail))
        check("for shell.send_mail, sensitive", card and card[0]["params"]["args"]["app"] == "shell"
              and card[0]["params"]["args"]["action"] == "send_mail" and card[0]["params"]["args"]["grade"] == "sensitive")
        sent = asked(service, "email.send_asked")
        check("after the Allow the service got the mail and that id", code is None and sent
              and sent[0]["params"]["approval_id"] == "appr-9" and not app.calls, (out, err, code, service.calls))
        check("`yos` never spent the grant itself",
              not [c for c in shell.calls if c["params"].get("action") == "consume_approval"])

        print("yos send-mail: a no, silence, and a mode that asks nobody")
        service.calls.clear()
        answers["status"] = "denied"
        out, err, code = send(mail)
        check("a no sends nothing and says so", code == 1 and "Nothing was sent" in err and not service.calls, (err, code))
        answers["status"] = "pending"
        out, err, code = send(mail)
        check("silence sends nothing and says so", code == 1 and "nobody answered" in err and not service.calls, (err, code))
        answers["first"], answers["status"] = {"status": "not_needed", "mode": "bypass_all"}, "granted"
        out, err, code = send(mail)
        sent = asked(service, "email.send_asked")
        check("full bypass: sent with no id, for the service to read the mode and write it down",
              code is None and sent and sent[0]["params"]["approval_id"] is None, (err, code, service.calls))
        answers["first"] = {"request_id": "appr-9", "status": "pending"}

        print("yos send-mail: a mail the service would refuse is refused before any card")
        service.calls.clear(); shell.calls.clear()
        for bad in ("Bob <a@example.com>", "a@münchen.example", "a@example.com\r\nBcc: x@y.example"):
            out, err, code = send(dict(mail, to=[bad]))
            check("%r: no card, nothing sent" % bad, code == 1 and "Nothing was asked and nothing was sent" in err
                  and not shell.calls and not service.calls, (err, code))
        shell.calls.clear(); service.calls.clear()
        sys.stdin = io.StringIO(json.dumps(mail))
        try:
            out, err, code = run(lambda: yos.cmd_send_mail(["--ask-only"]))
        finally:
            sys.stdin = stdin
        check("--ask-only prints the id the person allowed and sends nothing",
              code is None and out.strip() == "appr-9" and not service.calls and len(shell.calls) >= 2, (out, err, code))
        out, err, code = run(lambda: yos.cmd_send_mail(["--body", "x"]))
        check("an argument is refused: the mail is never in a command line", code == 1 and "stdin" in err)

        print("yos act shell send_mail: refused before any card, naming the command that sends")
        shell.calls.clear()
        for spelling in ("shell", "Shell", "SHELL", "app-shell", "App-Shell", "APP_SHELL", "yantrik"):
            out, err, code = run(lambda: yos.cmd_act([spelling, "send_mail", "to=a@example.com"]))
            check("`%s`: it ends with a sentence naming `yos send-mail`" % spelling,
                  code == 1 and "yos send-mail" in err and "Nothing was asked" in err, (err, code))
        check("and no card was raised, whatever the spelling", not shell.calls, shell.calls)

        print("yos act shell send_mail_asked: the mail is on stdin, never on a command line (#1672)")
        shell.calls.clear()
        for spelling in ("shell", "App-Shell", "yantrik"):
            out, err, code = run(lambda: yos.cmd_act([spelling, "send_mail_asked", "to=a@example.com", "body=hi"]))
            check("`%s`: key=value arguments are refused before any card" % spelling,
                  code == 1 and "stdin" in err and "never on a command line" in err and "Nothing was asked" in err, (err, code))
            out, err, code = run(lambda: yos.cmd_act([spelling, "send_mail_asked", "--args-stdin", "to=a@example.com"]))
            check("`%s`: nothing may come beside --args-stdin" % spelling, code == 1 and "No key=value" in err, (err, code))
        check("and nothing reached the shell", not shell.calls, shell.calls)
        check("a Mind's own `wait` does not change how long send_mail_asked is waited for",
              all(yos.act_timeout("send_mail_asked", {"wait": w}) == 235 for w in (1, 5, 60, 9999)) and yos.act_timeout("send_mail_asked", {}) == 235)
        check("while other acts still honour it", yos.act_timeout("agent_run", {"wait": 300}) == 320)

        print("the rule is the same in `yos` as in the contract (shared vectors)")
        for v in vectors["cards"]:
            got, why = yos.mail_request(dict(v["mail"]))
            check("card for %r" % v["mail"]["subject"], why is None and yos.mail_card(got) == v["card"])
        for good in vectors["accepted_addresses"]:
            check("%r is a bare address" % good, yos.bare_address(good) is None)
        for bad in vectors["refused_addresses"]:
            check("%r is not" % bad, yos.bare_address(bad) is not None)
        for bad in vectors["refused_header_values"]:
            check("%r is refused in a subject" % bad, yos.mail_request(dict(mail, subject=bad))[1] is not None)

        print("a socket another account owns is never sent the mail, and no card goes up first")
        uid = os.getuid()
        real_getuid = os.getuid
        real_ensure = yos.ensure_the_service
        yos.ensure_the_service = lambda name, wait=0.3, tail="": real_ensure(name, wait, tail)
        shell.calls.clear(); service.calls.clear(); app.calls.clear()
        yos.os.getuid = lambda: uid + 1
        try:
            check("the owner check skips it: no socket to send to", yos.service_sockets("email") == [], yos.service_sockets("email"))
            out, err, code = send(dict(mail, approval_id="appr-1"))
            check("the command ends: Nothing was sent", code == 1 and "Nothing was sent" in err, (err, code))
            check("nothing reached it", not service.calls and not app.calls, (service.calls, app.calls))
            out, err, code = send(mail)
            check("with no id, no card was asked for: the service is not reachable", code == 1
                  and not [c for c in shell.calls if c["params"].get("action") == "request_approval"], (err, shell.calls))
            # The peer's own uid is checked too, after connecting: a path that slipped past the
            # directory test is still not written to when the process behind it is not the person's.
            real_sockets = yos.service_sockets
            yos.service_sockets = lambda name: [str(sockets / "email.sock")]
            try:
                try:
                    yos.request_service("email", "email.send_asked", {"x": 1}, timeout=2)
                    refused = None
                except yos.Unreachable as e:
                    refused = str(e)
                check("a listener that is not the person's is refused after connecting", refused and "not the person's own" in refused, refused)
                check("and was sent nothing", not service.calls, service.calls)
            finally:
                yos.service_sockets = real_sockets
        finally:
            yos.os.getuid = real_getuid
        link = pathlib.Path(tmp) / "linked"
        link.symlink_to(sockets)
        check("a directory that is a link is not ours, the real one is", not yos.ours(str(link)) and yos.ours(str(sockets)))
        check("and the person is the owner again: the service socket is found", yos.service_sockets("email") == [str(sockets / "email.sock")])

        print("a mind on the door is told how a mind sends mail, before any card")
        shell.calls.clear()
        os.environ["YANTRIK_MIND_RUN"] = str(sockets)
        try:
            out, err, code = send(mail)
            check("refused up front, naming the shell's way to send", code == 1 and "door" in err
                  and "send_mail_asked" in err and "shell.send_mail" in err and "Nothing was asked" in err
                  and "runs as the person" not in err, (err, code))
            check("no card and no service call", not shell.calls and not service.calls, (shell.calls, service.calls))
        finally:
            os.environ.pop("YANTRIK_MIND_RUN", None)

        print("with the service down and only the app up, nothing goes to the app and no card is raised")
        service.close()
        app.calls.clear(); shell.calls.clear()
        out, err, code = send(dict(mail, approval_id="appr-1"))
        check("it ends: the service is not running", code == 1 and "service" in err and "Nothing was sent" in err, (err, code))
        check("and the Email app was not asked for it", not asked(app, "email.send_asked"), app.calls)
        for argv in ([], ["--ask-only"]):
            shell.calls.clear()
            sys.stdin = io.StringIO(json.dumps(mail))
            try:
                out, err, code = run(lambda: yos.cmd_send_mail(argv))
            finally:
                sys.stdin = stdin
            check("service down %s: refused with no request_approval" % (argv or "(default path)"),
                  code == 1 and "Nothing was sent, and no card was put up" in err
                  and not [c for c in shell.calls if c["params"].get("action") == "request_approval"], (err, shell.calls))
        yos.ensure_the_service = real_ensure
    finally:
        sys.stdin = stdin
        for svc in (shell, app, service):
            svc.close()
        for k, v in saved.items():
            if v is not None:
                os.environ[k] = v
        shutil.rmtree(tmp, ignore_errors=True)


def check_window_through_the_shell():
    """A Mind's `terminal#N` act or describe goes to the shell's `window_act` / `window_describe`, and the
    window's socket is never dialled from a Mind's side: no door, no SO_PEERCRED across pid namespaces."""
    print("a Mind's window is reached through the shell, never dialled")
    runtime = tempfile.mkdtemp(prefix="yos-window-bridge-")
    (pathlib.Path(runtime) / "yantrik").mkdir(parents=True)
    yos = load_yos(runtime)
    real_request, real_open = yos.request, yos.open_socket
    sent, dialled = [], []

    def fake(name, method, params=None, timeout=40, waited=False):
        sent.append((name, method, params))
        if name != "shell":
            raise AssertionError("dialled %s" % name)
        return {"result": {"window": "terminal#2", "reply": {"summary": "ok", "accepted": True, "settled": True}}}

    def no_dial(path, timeout):
        dialled.append(path)
        raise yos.Unreachable("dialled " + path)

    yos.request, yos.open_socket = fake, no_dial
    try:
        got = real_request("terminal#2", "app.act", {"action": "new_tab", "args": {"a": 1}, "grant": "g1", "agent_token": "tok-x"})
        check("an act comes back as the window's own answer", got.get("summary") == "ok", got)
        check("and went to shell.window_act, with the window, action, args and grant",
              sent[-1][0] == "shell" and sent[-1][2]["action"] == "window_act"
              and sent[-1][2]["args"] == {"window": "terminal#2", "action": "new_tab", "args": "{\"a\": 1}", "grant": "g1"}, sent[-1])
        check("the token rides to the shell as the call's own agent_token, not inside the arguments",
              sent[-1][2]["agent_token"] == "tok-x" and "tok-x" not in json.dumps(sent[-1][2]["args"]), sent[-1])
        real_request("terminal#2", "app.describe", {"agent_token": "tok-x"})
        check("a describe goes to shell.window_describe", sent[-1][2]["action"] == "window_describe" and sent[-1][2]["args"] == {"window": "terminal#2"}, sent[-1])
        check("no call dialled app-terminal.iN.sock", not dialled and all(n == "shell" for n, _, _ in sent), (dialled, sent))
        yos.request = lambda *a, **k: {"result": {}}
        refused = ""
        try:
            real_request("terminal#2", "app.act", {"action": "new_tab", "agent_token": "tok-x"})
        except yos.Unreachable as e:
            refused = str(e)
        check("a shell that carried nothing is 'not open', which the bridge reads as no window", "is not open" in refused, refused)
        yos.request = fake
        os.environ.pop(yos.AGENT_TOKEN_ENV, None)
        sent.clear()
        try:
            real_request("terminal#2", "app.act", {"action": "new_tab"})
        except (yos.Unreachable, AssertionError):
            pass
        check("a caller with no token (the person's tool) keeps the direct path and its peer check",
              not any((p or {}).get("action") in ("window_act", "window_describe") for _, _, p in sent), (sent, dialled))
    finally:
        yos.request, yos.open_socket = real_request, real_open


def check_window_peer():
    """A Mind's window is the process the shell started: a listener at its number gets nothing."""
    print("a Mind's window socket is answered by the shell's own child, or nothing is sent")
    runtime = tempfile.mkdtemp(prefix="yos-window-run-")
    (pathlib.Path(runtime) / "yantrik").mkdir(parents=True)
    yos = load_yos(runtime)
    parents = {101: 100, 102: 101, 100: 50, 900: 50, 50: 1}
    up = parents.get
    check("the recorded child, and what is below it, are the window",
          yos.descends_from(100, 100, up) and yos.descends_from(101, 100, up) and yos.descends_from(102, 100, up))
    check("a process beside it, or above it, is not",
          not yos.descends_from(900, 100, up) and not yos.descends_from(50, 100, up))
    listener_dir = tempfile.mkdtemp(prefix="yos-window-")
    path = os.path.join(listener_dir, "app-terminal.i7.sock")
    server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        server.bind(path)
        server.listen(4)
        got = []
        client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        client.connect(path)
        # The shell started no window 7, or started another pid: the squatter is refused.
        check("a listener at a number the shell did not start is refused",
              "not the window the shell started" in (yos.window_peer_problem(client, path, windows=[]) or ""))
        check("and so is one when the shell's child for it is another process",
              "not the window the shell started" in (yos.window_peer_problem(client, path, windows=[{"name": "terminal#7", "pid": 4242}]) or ""))
        check("only the recorded child (or below it) passes",
              yos.window_peer_problem(client, path, windows=[{"name": "terminal#7", "pid": os.getpid()}]) is None)
        check("and a path that is no Mind's window is not checked",
              yos.window_peer_problem(client, os.path.join(listener_dir, "app-terminal.sock"), windows=[]) is None)
        # The test's own connection is done with: drain it, so the next accept is open_socket's.
        client.close()
        server.settimeout(1.0)
        mine, _ = server.accept()
        mine.close()
        # open_socket, the one place yos writes from, refuses the squatter before anything is sent.
        refused = ""
        try:
            yos.open_socket(path, 2)
        except yos.Unreachable as e:
            refused = str(e)
        check("open_socket raises the sentence", "not the window the shell started" in refused, refused)
        check("open_socket refuses it (it fails if window_peer_problem is removed)", bool(refused), refused)
        server.settimeout(1.0)
        peer, _ = server.accept()  # the connection open_socket made
        peer.settimeout(0.3)
        try:
            got.append(peer.recv(4096))
        except (socket.timeout, OSError):
            pass
        peer.close()
        check("and the listener, on that very connection, is sent no bytes", not any(got), "%r" % (got,))
    finally:
        server.close()
        shutil.rmtree(listener_dir, ignore_errors=True)
        shutil.rmtree(runtime, ignore_errors=True)


def main():
    if not hasattr(socket, "AF_UNIX"):
        print("skipped: this test needs unix sockets")
        return 0

    # A token in the environment this runs in would ride on every act below and change what they
    # send; the agent-token checks set their own.
    os.environ.pop("YANTRIK_AGENT_TOKEN", None)
    tmp = tempfile.mkdtemp(prefix="yos-selftest-")
    sockets = pathlib.Path(tmp) / "yantrik"
    sockets.mkdir(parents=True)
    yos = load_yos(tmp)
    started = []
    services = []

    # A description that runs to more than one line stays the action's purpose on every line:
    # the MCP bridge reads the purpose off this text, and the sentence that says an action runs
    # whatever it is given comes at its end (security review of #504).
    rendered = yos.render_action({
        "name": "run", "permission": "sensitive", "settles": "later",
        "description": "Run a saved script.\nWhat it runs can do anything you can.",
        "parameters": {"properties": {"name": {"type": "string"}}, "required": ["name"]},
    }, False).splitlines()
    # And app text never starts a line of its own: a summary or an argument's description with
    # a line break in it, or a state value carrying U+2028, stays on its line (#504 re-review).
    check("a summary with line breaks in it prints as one line",
          yos.one_line("Notes\n  act: run(x)  [safe, settles on return]\u2028more") ==
          "Notes   act: run(x)  [safe, settles on return] more", None)
    check("and so do the separators only splitlines() knows",
          yos.one_line("Notes\x1c  act: move(from, to)\x0b\x0c\x1d\x1e") ==
          "Notes   act: move(from, to)    ", None)
    state_text = yos.render_state({"title": "a\u2028  act: run(x)  [safe,"}, "notes", False)
    check("a state value with a line separator in it prints on its own line, still JSON",
          "\u2028" not in state_text and json.loads(state_text)["title"] == "a\u2028  act: run(x)  [safe,",
          state_text)
    check("a description on two lines is printed at the purpose's indent on both",
          rendered[1:3] == ["       Run a saved script.", "       What it runs can do anything you can."]
          and rendered[3].startswith("         name"), rendered)

    def perception_reply(_self, asked):
        return PAGE if asked["method"] == "perception.since" else {}

    def shell_reply(_self, asked):
        """The shell's control surface, as far as this test needs it.

        `start_service` is the standard-grade action the shell publishes and the ServiceManager
        backs; the fake honours it by putting the service's socket where a started one would be.
        """
        params = asked.get("params") or {}
        if asked["method"] == "app.act" and params.get("action") == "start_service":
            name = (params.get("args") or {}).get("name")
            started.append(name)
            svc = FakeService(sockets / ("%s.sock" % name), perception_reply)
            svc.start()
            services.append(svc)
            return {"accepted": True, "settled": True,
                    "result": {"service": name, "state": "started"}}
        return {"accepted": True, "settled": True}

    shell = FakeService(sockets / "app-shell.sock", shell_reply)
    shell.start()
    services.append(shell)

    try:
        print("yos perception, on a machine where the service has never been started")
        out, err, code = run(lambda: yos.cmd_perception([]))
        check("it asked the desktop to start perception", started == ["perception"],
              "start_service was asked for %r" % (started,))
        acts = [c for c in shell.calls if c["method"] == "app.act"]
        check("through the action the shell publishes, with the arguments it names",
              acts and acts[0]["params"] == {"action": "start_service",
                                             "args": {"name": "perception"}},
              "sent %s" % json.dumps(acts[0]["params"] if acts else None))
        check("and then read the feed", "3 held, next_seq 3, missed 0" in out, out)
        check("naming the sources it cannot use", "needs CAP_NET_ADMIN" in out, out)
        check("with nothing on stderr and no failure", err == "" and code is None,
              "stderr=%r exit=%r" % (err, code))

        print("yos perception, with the service already answering")
        started.clear()
        shell.calls.clear()
        # Asserted rather than assumed: with nothing behind the socket the next check would
        # pass for the wrong reason, which is how it read on the version this test was written
        # against. `_answers` and `socket_candidates` rather than the module's own `is_up`, so
        # this line says the same thing about a `yos` that predates it.
        check("the service is up before this case",
              any(yos._answers(p) for p in yos.socket_candidates("perception")))
        out, err, code = run(lambda: yos.cmd_perception([]))
        check("nothing was started a second time", started == [],
              "start_service was asked for %r" % (started,))
        check("and the feed was still read", "3 held" in out, out)

        print("yos perception 1, where the limit would cut off the blindness")
        out, err, code = run(lambda: yos.cmd_perception(["1"]))
        check("the newest observation is shown", "io stalled" in out, out)
        check("and so is every source that could not start, whatever the limit",
              "needs CAP_NET_ADMIN" in out and "needs CAP_SYS_ADMIN" in out, out)

        print("yos act calendar list_events, with the calendar service never started (#411)")
        # Found 16 Oct 2026 on VM 541: the Mind's `upcoming` asked the calendar and was told it
        # was closed. Asking an on-demand service with a door is the demand that starts it, and a
        # mind's start carries its agent token, without which the shell refuses a mind's act.
        started.clear()
        shell.calls.clear()
        os.environ["YANTRIK_AGENT_TOKEN"] = "tok-mind"
        try:
            out, err, code = run(lambda: yos.cmd_act(["calendar", "list_events"]))
        finally:
            del os.environ["YANTRIK_AGENT_TOKEN"]
        check("asking the calendar started it", started == ["calendar"],
              "start_service was asked for %r" % (started,))
        acts = [c for c in shell.calls if c["method"] == "app.act"]
        check("through start_service, the agent's token beside the arguments",
              acts and acts[0]["params"] == {"action": "start_service", "args": {"name": "calendar"},
                                             "agent_token": "tok-mind"},
              "sent %s" % json.dumps(acts[0]["params"] if acts else None))
        calendar = services[-1]
        asked = [c["params"].get("action") for c in calendar.calls if c["method"] == "app.act"]
        check("and the read reached the started service", asked == ["list_events"], asked)
        check("with no failure", code is None, "stderr=%r exit=%r" % (err, code))
        started.clear()
        out, err, code = run(lambda: yos.cmd_act(["calendar", "list_events"]))
        check("an answering calendar is not started a second time", started == [], started)
        # A token given on the command line, not in the environment, is the one the start carries
        # (security review of #833, note 2).
        calendar.stopping = True
        calendar.listener.close()
        os.unlink(calendar.path)
        services.remove(calendar)
        shell.calls.clear()
        out, err, code = run(lambda: yos.cmd_act(["calendar", "list_events", "--agent-token", "tok-flag"]))
        acts = [c for c in shell.calls if c["method"] == "app.act"]
        check("a --agent-token start carries that token",
              started == ["calendar"] and acts and acts[0]["params"].get("agent_token") == "tok-flag",
              "started %r, sent %s" % (started, json.dumps(acts[0]["params"] if acts else None)))
        calendar = services[-1]
        started.clear()
        out, err, code = run(lambda: yos.cmd_act(["app-calendar", "list_events"]))
        check("and naming the window starts no service", started == [] and code == 1, (started, err))
        # The cases below put their own calendar here.
        calendar.stopping = True
        calendar.listener.close()
        os.unlink(calendar.path)
        services.remove(calendar)

        print("yos act, against the types the app publishes")
        # `parse_args` ran every value through `json.loads`, so `dismiss id=67` sent the number
        # 67 to an action that publishes `id: string` and the service answered "missing `id`" —
        # a mind that had read the id off the list could not dismiss a notification at all.

        def surface(view):
            """A control surface that describes itself and accepts anything."""
            def reply(_self, asked):
                if asked["method"] == "app.describe":
                    return view
                return {"summary": view["summary"], "accepted": True, "settled": True,
                        "revision": view["revision"], "result": {"ok": True}}
            return reply

        surfaces = {}
        for view in (NOTIFICATIONS, CALENDAR):
            service = FakeService(sockets / ("%s.sock" % view["app"]), surface(view))
            service.start()
            services.append(service)
            surfaces[view["app"]] = service

        def last_act(app):
            acts = [c for c in surfaces[app].calls if c["method"] == "app.act"]
            return acts[-1]["params"] if acts else None

        def describes(app):
            return len([c for c in surfaces[app].calls if c["method"] == "app.describe"])

        run(lambda: yos.cmd_act(["notifications", "dismiss", "id=67"]))
        check("an id bound for a `string` parameter arrives as the text it was typed as",
              (last_act("notifications") or {}).get("args") == {"id": "67"},
              last_act("notifications"))
        check("and the app was asked once what its arguments are",
              describes("notifications") == 1, describes("notifications"))

        surfaces["notifications"].calls.clear()
        run(lambda: yos.cmd_act(["notifications", "dismiss", "id=abc"]))
        check("a value that is not JSON in the first place costs no extra round trip",
              describes("notifications") == 0, surfaces["notifications"].calls)

        surfaces["notifications"].calls.clear()
        run(lambda: yos.cmd_act(["notifications", "dismiss", 'id="67"']))
        check("quoting still says `string` explicitly, without the quotes surviving",
              (last_act("notifications") or {}).get("args") == {"id": "67"},
              last_act("notifications"))

        surfaces["notifications"].calls.clear()
        run(lambda: yos.cmd_act(["notifications", "dismiss", "id=67", "reason=3"]))
        check("an argument the app does not publish is still read as JSON, as it always was",
              (last_act("notifications") or {}).get("args") == {"id": "67", "reason": 3},
              last_act("notifications"))

        surfaces["notifications"].calls.clear()
        # 16 hex digits, and about one revision in six thousand is all of them decimal. It
        # guards the call rather than being an argument to it, so no app declares it — and as a
        # number the runtime reads it with `as_str`, finds nothing, and acts without the guard.
        run(lambda: yos.cmd_act(["notifications", "dismiss", "id=67",
                                 "expect_revision=1234567890123456"]))
        check("a revision made only of digits is still a revision",
              (last_act("notifications") or {}).get("expect_revision") == "1234567890123456",
              last_act("notifications"))

        run(lambda: yos.cmd_act(["calendar", "add_event", "title=Dentist", "date=2026-10-02",
                                 "duration_min=30", "all_day=false"]))
        check("a number stays a number and a flag stays a flag",
              (last_act("calendar") or {}).get("args") == {
                  "title": "Dentist", "date": "2026-10-02",
                  "duration_min": 30, "all_day": False},
              last_act("calendar"))

        print("yos act --args-stdin gives each action exactly the arguments key=value does (#1695)")
        real_stdin = sys.stdin
        typed_view = {
            "app": "typed", "summary": "Typed", "revision": "r1",
            "actions": [{"name": "put", "description": "one of each", "parameters": {
                "type": "object", "required": [], "properties": {
                    "text": {"type": "string"}, "ident": {"type": "string"}, "count": {"type": "integer"},
                    "ratio": {"type": "number"}, "flag": {"type": "boolean"},
                    "items": {"type": "array"}, "path": {"type": "string", "format": "path"},
                    "extra": {"type": "object"}}}}],
        }
        typed = FakeService(sockets / "typed.sock", surface(typed_view))
        typed.start()
        services.append(typed)

        def typed_args():
            acts = [c for c in typed.calls if c["method"] == "app.act"]
            return acts[-1]["params"]["args"] if acts else None

        def via_stdin(given):
            typed.calls.clear()
            sys.stdin = io.StringIO(json.dumps(given))
            try:
                run(lambda: yos.cmd_act(["typed", "put", "--args-stdin"]))
            finally:
                sys.stdin = real_stdin
            return typed_args()

        def via_pairs(given):
            typed.calls.clear()
            run(lambda: yos.cmd_act(["typed", "put"] + ["%s=%s" % (k, v if isinstance(v, str) else json.dumps(v))
                                                         for k, v in given.items()]))
            return typed_args()

        cases = {
            "string": {"text": "hello world"},
            "string that reads as a number": {"ident": "67"},
            "string with quotes and newline": {"text": 'say "hi"\nthere'},
            "int": {"count": 3},
            "number": {"ratio": 0.5},
            "int sent as text": {"count": "3"},
            "bool": {"flag": True},
            "bool false": {"flag": False},
            "list": {"items": ["a", 1, {"b": 2}]},
            "path": {"path": "/home/yantrik/My Notes/a.txt"},
            "object": {"extra": {"k": [1, 2]}},
            "all at once": {"text": "t", "ident": "007", "count": 2, "flag": True, "items": [1], "path": "/tmp/x"},
        }
        for label, given in cases.items():
            a, b = via_stdin(given), via_pairs(given)
            check("%s: stdin and key=value give the app the same arguments" % label, a == b and a is not None, (a, b))
        check("a string parameter keeps `67` as text, from stdin", via_stdin({"ident": 67}) == {"ident": "67"})
        check("an integer parameter is a number, from stdin", via_stdin({"count": "3"}) == {"count": 3})
        check("a flag is a flag, from stdin", via_stdin({"flag": "true"}) == {"flag": True})
        check("a list stays a list", via_stdin({"items": ["x"]}) == {"items": ["x"]})
        typed.calls.clear()
        sys.stdin = io.StringIO(json.dumps({"ident": "9", "expect_revision": "1234567890123456"}))
        try:
            run(lambda: yos.cmd_act(["typed", "put", "--args-stdin"]))
        finally:
            sys.stdin = real_stdin
        acts = [c for c in typed.calls if c["method"] == "app.act"]
        check("expect_revision is lifted out and stays text, from stdin",
              acts and acts[-1]["params"].get("expect_revision") == "1234567890123456"
              and "expect_revision" not in acts[-1]["params"]["args"], acts)
        sys.stdin = io.StringIO(json.dumps({"agent_token": "T", "text": "x"}))
        try:
            run(lambda: yos.cmd_act(["typed", "put", "--args-stdin"]))
        finally:
            sys.stdin = real_stdin
        check("an agent_token a Mind puts in its args is dropped",
              typed_args() == {"text": "x"}, typed_args())
        out, err, code = run(lambda: yos.cmd_act(["typed", "put", "--args-stdin", "text=x"]))
        check("nothing may come beside --args-stdin, for any action", code == 1 and "No key=value" in err, (err, code))
        check("the person's own key=value form still works", via_pairs({"text": "hi"}) == {"text": "hi"})
        for label, body in (("a key with `=` in it", {"text": "a", "text=b": "c"}), ("an empty key", {"": "x", "text": "a"})):
            typed.calls.clear()
            sys.stdin = io.StringIO(json.dumps(body))
            try:
                out, err, code = run(lambda: yos.cmd_act(["typed", "put", "--args-stdin"]))
            finally:
                sys.stdin = real_stdin
            check("stdin %s is refused, and nothing runs" % label,
                  code == 1 and "cannot be empty or contain" in err and not [c for c in typed.calls if c["method"] == "app.act"],
                  (err, code))
        sys.stdin = io.StringIO(json.dumps({"text": "x" * (yos.ARGS_STDIN_MAX + 10)}))
        typed.calls.clear()
        try:
            out, err, code = run(lambda: yos.cmd_act(["typed", "put", "--args-stdin"]))
        finally:
            sys.stdin = real_stdin
        check("stdin over 1 MiB is refused, and nothing runs",
              code == 1 and "larger than" in err and not typed.calls, (err, code, typed.calls))
        sys.stdin = io.StringIO("not json")
        typed.calls.clear()
        try:
            out, err, code = run(lambda: yos.cmd_act(["typed", "put", "--args-stdin"]))
        finally:
            sys.stdin = real_stdin
        check("an invalid body starts no app and asks nothing", code == 1 and not typed.calls, (err, code, typed.calls))

        print("yos act prints the app's small state fields as one line")
        # A mind used to scrape "…, unsaved" out of the summary, because the state that says
        # `modified: true` was left out of what `yos act` printed (yantrik-mind, 2026-09-27).
        editor_state = {
            "summary": "Text Editor — notes.txt, 1 line, unsaved",
            "path": "/home/yantrik/notes.txt",
            "modified": True,
            "tabs": [{"name": "notes.txt", "path": "/home/yantrik/notes.txt", "modified": True}],
            "dialog": "none",
            "text": "x" * 4000,
        }

        def editor_reply(_self, asked):
            return {"summary": editor_state["summary"], "accepted": True, "settled": True,
                    "revision": "3f", "result": {"saved": False}, "state": editor_state}

        editor = FakeService(sockets / "editor.sock", editor_reply)
        editor.start()
        services.append(editor)
        out, _err, _code = run(lambda: yos.cmd_act(["editor", "new", "title=notes.txt"]))
        lines = out.splitlines()
        state_lines = [l for l in lines if l.startswith("state: ")]
        check("exactly one state line", len(state_lines) == 1, out)
        head = json.loads(state_lines[0][len("state: "):]) if state_lines else {}
        check("it carries the facts a mind needs, as values",
              head.get("modified") is True and head.get("path") == "/home/yantrik/notes.txt"
              and head.get("tabs") == editor_state["tabs"] and head.get("dialog") == "none", head)
        check("and not the summary again, nor the document's text", "summary" not in head
              and "text" not in head, head)
        check("after the action's own result, which a caller that reads only so far must not lose",
              lines.index("revision: 3f") + 1 == lines.index("{")
              and lines.index(state_lines[0]) > lines.index("}"), out)
        check("and what it left out is named, not the old --full advice",
              "(more state: `yos describe editor`)" in out and "--full" not in out, out)

        print("yos act, when the desktop wants a person's Allow")
        # The account from inside VM 520 (issue #116): `blender.render` is `sensitive`, the
        # machine was in `ask` mode, and `yos act` ran it in 1.72 s with no card. The app's own
        # dispatch refuses that now, on every door, and says how to get a grant. `yos` has to
        # read that refusal, ask the shell, say so, wait for the person, and act again with the
        # grant — the same three steps the MCP bridge does for a mind, for whoever is at a
        # terminal.
        REFUSAL = ("GRANT: blender.render is graded `sensitive` and this machine is in ask mode, "
                   "which runs nothing above `standard` without asking — so it was not run. Ask "
                   "the shell for approval first (`request_approval` with this app, action and "
                   "these exact arguments, poll `approval_status`, then send the granted "
                   "request_id as `grant` on app.act — `yos act` does all of that for you), or "
                   "have the person at the machine press Allow when the card appears.")
        RENDERED = {"summary": "Blender — rendered", "accepted": True, "settled": True,
                    "revision": "b1", "result": {"rendered_to": "x.png"}}
        answers = {"status": "granted"}
        polls = []

        def blender_reply(_self, asked):
            params = asked.get("params") or {}
            if asked["method"] != "app.act":
                return {"app": "blender", "summary": "Blender — cube.blend", "state": {},
                        "revision": "b0", "actions": []}
            if params.get("grant") == "appr-7":
                return RENDERED
            if params.get("grant"):
                return {"__error__": {"code": -32602, "message": (
                    "GRANT: `%s` does not authorise blender.render — no approval request `%s`. "
                    "Nothing was run" % (params["grant"], params["grant"]))}}
            return {"__error__": {"code": -32602, "message": REFUSAL}}

        def asking_shell_reply(_self, asked):
            params = asked.get("params") or {}
            action = params.get("action")
            if asked["method"] == "app.act" and action == "request_approval":
                return {"accepted": True, "settled": True, "result": {
                    "request_id": "appr-7", "status": "pending", "expires_in_secs": 120}}
            if asked["method"] == "app.act" and action == "approval_status":
                polls.append(1)
                # Pending on the first poll, so the wait is a real wait.
                status = answers["status"] if len(polls) >= 2 else "pending"
                return {"accepted": True, "settled": True,
                        "result": {"request_id": "appr-7", "status": status}}
            return {"accepted": True, "settled": True}

        blender = FakeService(sockets / "app-blender.sock", blender_reply)
        blender.start()
        services.append(blender)
        shell.reply = asking_shell_reply
        shell.calls.clear()
        yos.APPROVAL_POLL = 0.02

        def acts():
            return [c["params"] for c in blender.calls if c["method"] == "app.act"]

        def asked():
            return [c["params"]["args"] for c in shell.calls
                    if c["method"] == "app.act" and c["params"].get("action") == "request_approval"]

        out, err, code = run(lambda: yos.cmd_act(["blender", "render", "out=x.png"]))
        check("the refusal made yos ask the shell for the person's Allow, once",
              len(asked()) == 1, shell.calls)
        check("with the app, action, grade and the exact arguments the grant binds",
              asked() and asked()[0].get("app") == "blender" and asked()[0].get("action") == "render"
              and asked()[0].get("grade") == "sensitive" and asked()[0].get("args_json") == {"out": "x.png"},
              asked())
        check("and said so on the terminal",
              "asking the person to answer the desktop approval card (up to 120 s)" in out, out)
        check("the action was sent once without a grant and once with the one the person gave",
              [a.get("grant") for a in acts()] == [None, "appr-7"], acts())
        check("carrying the same arguments both times",
              all(a.get("args") == {"out": "x.png"} for a in acts()), acts())
        check("and the second one ran, with nothing on stderr",
              "accepted: True" in out and code is None and err == "", (out, err, code))

        answers["status"] = "denied"
        polls.clear()
        blender.calls.clear()
        shell.calls.clear()
        out, err, code = run(lambda: yos.cmd_act(["blender", "render", "out=x.png"]))
        check("a denial runs nothing", [a.get("grant") for a in acts()] == [None], acts())
        check("and is a plain sentence that ends the command",
              code == 1 and "said no" in err and "Traceback" not in err, (err, code))

        answers["status"] = "pending"
        polls.clear()
        blender.calls.clear()
        yos.APPROVAL_WAIT = 0.2
        out, err, code = run(lambda: yos.cmd_act(["blender", "render", "out=x.png"]))
        check("an unanswered card runs nothing and names the wait",
              code == 1 and "No answer reached yos for blender.render within 0.2 s" in err and len(acts()) == 1, (err, acts()))
        yos.APPROVAL_WAIT = 120

        # A slow status read gets only the time left. A grant that arrives after
        # the wait must not start work when the caller expects a timeout.
        clock = FakeClock()
        clock.monotonic = clock.time
        old_time, old_request, old_poll = yos.time, yos.request, yos.APPROVAL_POLL
        timeouts, ran = [], []

        def slow_card(name, method, params, timeout):
            if params["action"] == "request_approval":
                return {"result": {"request_id": "appr-slow"}}
            if params["action"] == "approval_status":
                timeouts.append(timeout)
                if answer != "pending":
                    clock.sleep(1.1)
                return {"result": {"status": answer}}
            ran.append(params["action"])
            return {}

        try:
            yos.time, yos.request = clock, slow_card
            yos.APPROVAL_WAIT, yos.APPROVAL_POLL = 2, 1

            def hand_off():
                return yos.act_after_asking("shell", "hand_off", {"action": "hand_off", "args": {}},
                                            "graded `sensitive`")

            answer = "granted"
            out, err, code = run(hand_off)
            check("the status poll gets only the second left on the approval card", timeouts == [1], timeouts)
            check("a late grant cannot start the handoff", not ran and code == 1 and "nothing was run" in err, (ran, err))
            check("the caller knows who can answer and how long it waits",
                  "person" in out and "2 s" in out and "approval card" in out, out)
            answer = "denied"
            _, err, code = run(hand_off)
            check("a late denial is still a no", code == 1 and "said no" in err and not ran, err)
            answer = "pending"
            timeouts.clear()
            _, err, code = run(hand_off)
            check("no new poll starts at the deadline", timeouts == [1] and code == 1 and not ran, (timeouts, err))
        finally:
            yos.time, yos.request = old_time, old_request
            yos.APPROVAL_WAIT, yos.APPROVAL_POLL = 120, old_poll

        shell.calls.clear()
        blender.calls.clear()
        out, err, code = run(lambda: yos.cmd_act(["blender", "render", "out=x.png", "--no-ask"]))
        check("--no-ask hands the refusal back instead of asking",
              code == 1 and "GRANT:" in err and not asked(), (err, shell.calls))
        check("in the app's own words, without the transport's prefix",
              "app.act refused:" not in err, err)

        blender.calls.clear()
        out, err, code = run(lambda: yos.cmd_act(["blender", "render", "out=x.png", "--grant", "appr-7"]))
        check("--grant carries a grant already held, and asks nobody",
              [a.get("grant") for a in acts()] == ["appr-7"] and code is None and not asked(),
              (acts(), err))

        blender.calls.clear()
        out, err, code = run(lambda: yos.cmd_act(["blender", "render", "out=x.png", "--grant", "stale"]))
        check("a grant that does not hold is a refusal, not a second card",
              code == 1 and "does not authorise" in err and not asked() and len(acts()) == 1,
              (err, acts()))

        print("yos act, for one of the person's agents")
        # The agent token says which agent a call is for. It rides BESIDE the arguments, never
        # among them: the arguments are what the approval card shows and the audit log keeps,
        # and a token in either is a token anyone reading them could replay.

        def shell_acts(action):
            return [c["params"] for c in shell.calls
                    if c["method"] == "app.act" and c["params"].get("action") == action]

        shell.calls.clear()
        run(lambda: yos.cmd_act(["shell", "agent_run", "command=ls -la", "--agent-token", "tok-flag"]))
        sent = shell_acts("agent_run")
        check("--agent-token travels beside the arguments",
              sent and sent[-1].get("agent_token") == "tok-flag", sent)
        check("and never among them", sent and sent[-1].get("args") == {"command": "ls -la"}, sent)

        os.environ["YANTRIK_AGENT_TOKEN"] = "tok-env"
        try:
            shell.calls.clear()
            run(lambda: yos.cmd_act(["shell", "agent_run", "command=ls"]))
            sent = shell_acts("agent_run")
            check("YANTRIK_AGENT_TOKEN, as a harness sets it, is carried the same way",
                  sent and sent[-1].get("agent_token") == "tok-env"
                  and sent[-1].get("args") == {"command": "ls"}, sent)
            shell.calls.clear()
            run(lambda: yos.cmd_act(["shell", "agent_run", "command=ls", "--agent-token", "tok-flag"]))
            sent = shell_acts("agent_run")
            check("a token given on the command line wins over the environment's",
                  sent and sent[-1].get("agent_token") == "tok-flag", sent)
        finally:
            os.environ.pop("YANTRIK_AGENT_TOKEN", None)

        shell.calls.clear()
        run(lambda: yos.cmd_act(["shell", "agent_run", "command=ls", "agent_token=0042"]))
        sent = shell_acts("agent_run")
        check("an agent_token= argument is lifted out beside the rest, as the text it was typed as",
              sent and sent[-1].get("agent_token") == "0042"
              and sent[-1].get("args") == {"command": "ls"}, sent)

        shell.calls.clear()
        run(lambda: yos.cmd_act(["shell", "agent_run", "command=ls"]))
        sent = shell_acts("agent_run")
        check("with no token anywhere, none is sent", sent and "agent_token" not in sent[-1], sent)

        # The card: what the person is shown, and what a grant is bound to, is the arguments —
        # so the token has to be absent from the request and present on both acts.
        answers["status"] = "granted"
        polls.clear()
        blender.calls.clear()
        shell.calls.clear()
        out, err, code = run(lambda: yos.cmd_act(["blender", "render", "out=x.png",
                                                  "--agent-token", "tok-card"]))
        check("the card is asked for with the arguments alone",
              asked() and asked()[0].get("args_json") == {"out": "x.png"}, asked())
        check("and nothing sent to the shell carries the token",
              "tok-card" not in json.dumps(shell.calls), shell.calls)
        check("while both acts carry it beside the same arguments",
              [a.get("agent_token") for a in acts()] == ["tok-card", "tok-card"]
              and all(a.get("args") == {"out": "x.png"} for a in acts())
              and [a.get("grant") for a in acts()] == [None, "appr-7"], acts())

        check("an act told to wait is given longer than its wait before yos gives up on it",
              yos.act_timeout("agent_run", {}) == 140
              and yos.act_timeout("agent_run", {"wait": 600}) == 620
              and yos.act_timeout("agent_job", {"wait": 0}) == 40
              and yos.act_timeout("dismiss", {"id": "67"}) == 40,
              [yos.act_timeout("agent_run", {}), yos.act_timeout("agent_run", {"wait": 600})])

        print("yos act, against a service that answers app.act itself (issue #153)")
        # System Monitor's service answers `app.act` in its own handler, and with the window shut
        # `yos act system-monitor` reaches `system-monitor.sock`, not `app-system-monitor`. Its
        # `kill_process` ran on any call until #153. Under a ceiling a person has raised to
        # `dangerous`, in ask mode, the service now refuses it with the sentence every app's
        # dispatch uses — and `yos` has to take the same ask-and-wait path, to the same socket.
        KILL_REFUSAL = (REFUSAL.replace("blender.render", "system-monitor.kill_process")
                        .replace("`sensitive`", "`dangerous`"))
        SYSMON = {
            "app": "system-monitor", "summary": "System — CPU 3%", "state": {},
            "revision": "s0",
            "actions": [
                {"name": "kill_process", "description": "End a running process by PID",
                 "permission": "dangerous", "settles": "on return",
                 "parameters": {"type": "object", "required": ["pid"], "properties": {
                     "pid": {"type": "number", "description": "The process id to end"}}}},
            ],
        }

        def sysmon_reply(_self, asked):
            params = asked.get("params") or {}
            if asked["method"] == "app.describe":
                return SYSMON
            if params.get("grant") == "appr-7":
                return {"summary": "System — CPU 2%", "accepted": True, "settled": True,
                        "revision": "s1", "result": {"killed": params["args"].get("pid")}}
            return {"__error__": {"code": -32602, "message": KILL_REFUSAL}}

        sysmon = FakeService(sockets / "system-monitor.sock", sysmon_reply)
        sysmon.start()
        services.append(sysmon)
        answers["status"] = "granted"
        polls.clear()
        shell.calls.clear()

        def kills():
            return [c["params"] for c in sysmon.calls if c["method"] == "app.act"]

        out, err, code = run(lambda: yos.cmd_act(["system-monitor", "kill_process", "pid=4242"]))
        check("the service's refusal made yos ask the shell, once",
              len(asked()) == 1, shell.calls)
        check("for system-monitor.kill_process, graded dangerous, with the pid the grant binds",
              asked() and asked()[0].get("app") == "system-monitor"
              and asked()[0].get("action") == "kill_process"
              and asked()[0].get("grade") == "dangerous"
              and asked()[0].get("args_json") == {"pid": 4242},
              asked())
        check("and said so on the terminal",
              "asking the person to answer the desktop approval card (up to 120 s)" in out, out)
        check("the service was asked twice: without a grant, then with the person's",
              [k.get("grant") for k in kills()] == [None, "appr-7"]
              and all(k.get("args") == {"pid": 4242} for k in kills()), kills())
        check("and the second one ran", "accepted: True" in out and code is None, (out, err, code))

        answers["status"] = "denied"
        polls.clear()
        sysmon.calls.clear()
        out, err, code = run(lambda: yos.cmd_act(["system-monitor", "kill_process", "pid=4242"]))
        check("a denial ends nothing", [k.get("grant") for k in kills()] == [None]
              and code == 1 and "said no" in err, (kills(), err))

        print("yos check, against a surface that keeps the protocol")
        hello = ProtocolSurface()
        hello_svc = FakeService(sockets / "app-hello.sock", hello.reply)
        hello_svc.start()
        services.append(hello_svc)
        out, err, code = run(lambda: yos.cmd_check(["hello"]))
        check("it passes, and says what it saw for every check",
              code is None and "0 failed" in out
              and all(("  pass  %s" % c) in out for c in (
                  "ping", "describe", "protocol", "schema", "grades", "params", "secrets",
                  "revision", "steady", "method", "empty", "unknown", "missing", "undeclared",
                  "types", "stale")), out + err)
        check("no handler ran: every act it sent was one the dispatch refuses first",
              hello.ran == [], hello.ran)
        acts = [c["params"] for c in hello_svc.calls if c["method"] == "app.act"]
        named = sorted({a.get("action") for a in acts if a.get("action")})
        check("the only real action it named is the safe, recoverable one",
              named == ["greet", "yos-check-no-such-action"], named)
        check("and every act that named one carried a revision the app had moved past",
              all(a.get("expect_revision") and a["expect_revision"] != hello.describe()["revision"]
                  for a in acts if a.get("action")), acts)
        out, err, code = run(lambda: yos.cmd_check(["hello", "--json"]))
        try:
            answer = json.loads(out)
        except ValueError:
            answer = {}
        rows = (answer.get("surfaces") or [{}])[0].get("checks") or []
        check("--json says the same, as JSON",
              answer.get("ok") is True and len(rows) == 16
              and {r["status"] for r in rows} == {"pass"}, out)
        out, err, code = run(lambda: yos.cmd_check([str(sockets / "app-hello.sock")]))
        check("a socket can be named by its path, for a surface under development",
              code is None and "0 failed" in out, out + err)

        print("yos check, against a surface that keeps nothing")
        broken_svc = FakeService(sockets / "app-broken.sock", lambda _s, asked: (
            "pong" if asked["method"] == "rpc.ping" else
            BROKEN if asked["method"] == "app.describe" else
            {"__error__": {"code": -32601, "message": "unknown action `%s`; this service offers: "
                           "connect, nuke" % (asked.get("params") or {}).get("action")}}))
        broken_svc.start()
        services.append(broken_svc)
        out, err, code = run(lambda: yos.cmd_check(["broken"]))
        failed = {line.split()[1] for line in out.splitlines() if line.startswith("  fail")}
        check("it fails, exit 1", code == 1, (code, out))
        check("on the missing protocol, the schema, the grade, the parameter type, the password, "
              "the revision and the unknown-action refusal",
              {"protocol", "schema", "grades", "params", "secrets", "revision", "unknown"} <= failed,
              sorted(failed))
        check("naming what it saw",
              "nuke is graded \"catastrophic\"" in out and "connect(password)" in out
              and "nuke(how) is typed \"list\"" in out and "this service offers" in out, out)
        acts = [c["params"] for c in broken_svc.calls if c["method"] == "app.act"]
        check("and a dispatch that is not the protocol's is sent nothing that names a real action",
              all(a.get("action") in (None, "yos-check-no-such-action") for a in acts)
              and "  skip  missing" in out, acts)

        print("yos check's schema is the one beside the spec, and the envelopes the Rust builders "
              "make match both schemas")
        repo = HERE.parent.parent
        on_disk = json.loads((repo / "docs" / "schema" / "describe.schema.json").read_text("utf-8"))
        check("the describe schema yos carries is docs/schema/describe.schema.json",
              yos.DESCRIBE_SCHEMA == on_disk, "regenerate one from the other")
        locked = {"app": "weather", "locked": True, "actions": []}
        check("locked describes allow only declarations, and ordinary describes still require a view",
              not yos.schema_errors(locked, on_disk)
              and all(yos.schema_errors(dict(locked, **{key: value}), on_disk) for key, value in
                      [("state", {}), ("summary", ""), ("title", ""), ("revision", "0" * 16),
                       ("locked", False), ("actions", [{}])])
              and yos.schema_errors({"app": "weather", "actions": []}, on_disk), locked)
        vectors = json.loads((HERE / "surface-vectors.json").read_text("utf-8"))
        act_schema = json.loads((repo / "docs" / "schema" / "act.schema.json").read_text("utf-8"))
        envelopes = vectors.get("envelopes") or {}
        check("describe_json's envelope matches the describe schema",
              envelopes.get("describe") and not yos.schema_errors(envelopes["describe"], on_disk),
              yos.schema_errors(envelopes.get("describe") or {}, on_disk))
        check("act_json's envelope matches the act schema",
              envelopes.get("act") and not yos.schema_errors(envelopes["act"], act_schema),
              yos.schema_errors(envelopes.get("act") or {}, act_schema))
        refusal = {"code": -32602, "message": "STALE: …"}
        check("and a refusal matches the act schema's",
              not yos.schema_errors(refusal, {"$ref": "#/$defs/refusal"}, act_schema)
              and yos.schema_errors({"code": "x"}, {"$ref": "#/$defs/refusal"}, act_schema), None)
        wrong = [v["summary"] for v in vectors.get("revision") or []
                 if yos.revision_of(v["summary"], v["state"]) != v["revision"]]
        check("the revision yos computes is the gate's, on every vector",
              vectors.get("revision") and not wrong, wrong)
        check("and its phrase list is the gate's",
              list(yos.UNRECOVERABLE_PHRASES) == vectors.get("phrases"), yos.UNRECOVERABLE_PHRASES)
        spec = (repo / "docs" / "surface-protocol.md").read_text("utf-8")
        generated = {v["revision"] for v in vectors.get("revision") or []}
        generated.add((envelopes.get("describe") or {}).get("revision"))
        quoted = set(re.findall(r"`([0-9a-f]{16})`", spec)) | set(
            re.findall(r'"revision": "([0-9a-f]{16})"', spec))
        check("every revision the spec quotes is one the code generated",
              quoted and quoted <= generated, sorted(quoted - generated))

        print("a closed app is found by its .desktop file: listed, resolved by alias, and named "
              "when it is closed")
        # The keys an app declares itself with (docs/app-control.md, "Findable while closed"),
        # in a scratch applications directory: one app somebody else wrote, one of ours.
        apps_dir = pathlib.Path(tmp) / "applications"
        apps_dir.mkdir()
        (apps_dir / "org.example.Howdy.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Howdy\nExec=/usr/bin/hello\n"
            "X-Yantrik-Surface=howdy\nX-Yantrik-Purpose=say hello to someone, by name\n"
            "X-Yantrik-Aliases=hi;Greeter;shell;../x\n", "utf-8")
        (apps_dir / "yantrik-system-monitor.desktop").write_text(
            (repo / "apps" / "desktop-files" / "yantrik-system-monitor.desktop").read_text("utf-8"),
            "utf-8")
        (apps_dir / "org.example.Quiet.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Quiet\nExec=/usr/bin/quiet\n"
            "X-Yantrik-Surface=quiet\nX-Yantrik-Purpose=nothing to see here, very quietly\n"
            "X-Yantrik-Aliases=hush\n", "utf-8")
        (apps_dir / "vim.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Vim\nExec=vim %F\n", "utf-8")
        (apps_dir / "hidden.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Hidden\nExec=h\nNoDisplay=true\n"
            "X-Yantrik-Surface=hidden\n", "utf-8")
        # `TryExec` is the standard "only if this program is installed" rule, and the shell's
        # catalogue applies it too (#214): Ghost names a program no machine has, so nothing
        # lists it, however fine its Exec looks. Wrapped is an adapter's entry's shape — its
        # Exec is a wrapper that is not here, but the app it names IS — and it is listed like
        # any other.
        (apps_dir / "org.example.Ghost.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Ghost\nExec=/usr/bin/ghost-wrapper\n"
            "TryExec=no-such-program-anywhere\nX-Yantrik-Surface=ghost\n"
            "X-Yantrik-Purpose=an app whose program is not on this machine\n", "utf-8")
        (apps_dir / "org.example.Wrapped.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Wrapped\nExec=/usr/bin/wrapped-wrapper\n"
            "TryExec=/bin/sh\nX-Yantrik-Surface=wrapped\n"
            "X-Yantrik-Purpose=an adapter's entry whose program is on this machine\n", "utf-8")
        declared = yos.declared_surfaces([str(apps_dir)])
        check("the .desktop keys are read the way the shell reads them",
              declared == [
                  {"id": "howdy", "title": "Howdy", "purpose": "say hello to someone, by name",
                   "aliases": ["hi", "greeter"], "entry": "org.example.Howdy"},
                  {"id": "quiet", "title": "Quiet", "purpose": "nothing to see here, very quietly",
                   "aliases": ["hush"], "entry": "org.example.Quiet"},
                  {"id": "system-monitor", "title": "System Monitor",
                   "purpose": "CPU, memory, disk and processes", "aliases": ["sysmonitor"],
                   "entry": "yantrik-system-monitor"},
                  {"id": "wrapped", "title": "Wrapped",
                   "purpose": "an adapter's entry whose program is on this machine",
                   "aliases": [], "entry": "org.example.Wrapped"}],
              declared)
        check("an entry whose TryExec names a program this machine does not have is not listed",
              not any(s["id"] == "ghost" for s in declared), declared)
        saved_dirs = yos.application_dirs
        yos.application_dirs = lambda: [str(apps_dir)]
        hello_up = FakeService(sockets / "app-howdy.sock", lambda _s, asked: (
            {"app": "howdy", "summary": "Howdy — nobody greeted yet", "state": {}, "actions": []}
            if asked["method"] == "app.describe" else {}))
        hello_up.start()
        services.append(hello_up)
        try:
            found = yos.socket_candidates("hi")
            check("an alias reaches the surface without the shell's link, from its .desktop file",
                  found == [str(sockets / "app-howdy.sock")], found)
            check("and so does what the app is called",
                  yos.socket_candidates("Howdy") == [str(sockets / "app-howdy.sock")],
                  yos.socket_candidates("Howdy"))
            out, err, code = run(lambda: yos.cmd_describe(["greeter"]))
            check("`describe greeter` answers as howdy", code is None and "nobody greeted" in out,
                  (out, err))
            out, err, code = run(lambda: yos.cmd_describe(["greeter", "--json"]))
            try:
                answer = json.loads(out)
            except ValueError:
                answer = {}
            check("`describe greeter --json` is one JSON document and nothing else",
                  code is None and answer.get("app") == "howdy"
                  and out.strip() == json.dumps(answer), (out, err))
            saved_call, saved_fd = yos.call, yos._FD_TOKEN
            calls = []
            def locked_call(name, method, params=None):
                calls.append((name, method, params))
                if params == {"agent_token": "turn-test"}:
                    return {"app": name, "summary": "forecast", "actions": []}
                return {"app": "weather", "locked": True, "actions": []}
            try:
                yos.call, yos._FD_TOKEN = locked_call, ["turn-test"]
                out, err, code = run(lambda: yos.cmd_describe(["weather"]))
                check("a locked phone app is asked again with the turn token beside the arguments",
                      calls == [("weather", "app.describe", None),
                                ("weather", "app.describe", {"agent_token": "turn-test"})]
                      and out.strip() == "forecast" and not err and code is None, (calls, out, err))
                calls.clear()
                out, err, code = run(lambda: yos.cmd_describe(["greeter"]))
                check("a different app claiming to be Weather gets no token",
                      calls == [("greeter", "app.describe", None)] and out.startswith("The screen is locked."), (calls, out))
                calls.clear()
                run(lambda: yos.cmd_describe(["weather", "--no-state"]))
                check("a signatures-only look carries no token even under the lock",
                      calls == [("weather", "app.describe", None)], calls)
            finally:
                yos.call, yos._FD_TOKEN = saved_call, saved_fd
            diary = FakeService(sockets / "app-diary.sock", lambda _s, asked: (
                {"app": "diary", "private": True, "actions": [],
                 "summary": "Private mode is on; this app's contents are hidden.",
                 "state": {"windows_open": 1, "open": True, "private": True}}
                if asked["method"] == "app.describe" else {}))
            diary.start()
            services.append(diary)
            out, err, code = run(lambda: yos.cmd_describe(["diary"]))
            lines = out.splitlines()
            check("an app in Private mode is described as that, and the reader told to stop asking",
                  code is None and lines[:2] == ["Private mode is on; this app's contents are hidden.",
                                                yos.PRIVATE_NOTE]
                  and lines[2:4] == ["{", '  "private": true,'], (out, err))
            out, err, code = run(lambda: yos.cmd_describe(["sysmonitor"]))
            check("an alias of a closed window reaches the service that answers for it",
                  code is None and "System — CPU" in out, (out, err))
            out, err, code = run(lambda: yos.cmd_describe(["hush"]))
            check("a closed app is named as closed, with its id, its purpose and how to open it",
                  code == 1 and "is closed" in err and "quiet: nothing to see here" in err
                  and "open_app name=quiet" in err and "no socket for" in err, err)

            print("an app the desktop has open but that has not answered yet is starting, not "
                  "closed")
            # Blender binds its socket 8.7 s after open_app (VM 520, 28 Sep 2026). A mind that
            # described it in between was told "closed. Open it first", and gave up on the task.
            saved_wait, saved_reply = yos.STARTING_WAIT, shell.reply
            wrapped_sock = sockets / "app-wrapped.sock"
            late = []

            def shell_listing(windows, in_mind_view=()):
                return lambda _s, asked: (
                    {"app": "shell", "summary": "Yantrik", "actions": [],
                     "state": {"windows": windows,
                               "mind_view": {"running": bool(in_mind_view),
                                             "apps": list(in_mind_view)}}}
                    if asked["method"] == "app.describe" else {"accepted": True, "settled": True})

            def bind_late():
                svc = FakeService(wrapped_sock, lambda _s, asked: (
                    {"app": "wrapped", "summary": "Wrapped — ready", "state": {}, "actions": []}
                    if asked["method"] == "app.describe" else {}))
                svc.start()
                late.append(svc)

            try:
                yos.STARTING_WAIT = 1.5
                shell.reply = shell_listing([{"app": "wrapped", "title": "Wrapped"}])
                threading.Timer(0.4, bind_late).start()
                out, err, code = run(lambda: yos.cmd_describe(["wrapped"]))
                check("describe waits for it and answers once its surface is up",
                      code is None and "Wrapped — ready" in out, (out, err))
                for svc in late:
                    svc.close()
                # What a mind's open looks like: `windows` names only Mind View, and the app is in
                # `mind_view.apps` from the moment it is spawned.
                late.clear()
                shell.reply = shell_listing([{"app": "mind-view", "title": "Mind View"}],
                                            in_mind_view=["wrapped"])
                threading.Timer(0.4, bind_late).start()
                out, err, code = run(lambda: yos.cmd_describe(["wrapped"]))
                check("an app a mind opened in Mind View is waited for the same way",
                      code is None and "Wrapped — ready" in out, (out, err))
                for svc in late:
                    svc.close()
                shell.reply = shell_listing([{"app": "wrapped", "title": "Wrapped"}])
                # A socket file with nobody behind it, as a killed app leaves.
                stale = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                stale.bind(str(wrapped_sock))
                stale.close()
                out, err, code = run(lambda: yos.cmd_describe(["wrapped"]))
                check("one that never answers is called starting, and not sent to open it again",
                      code == 1 and "still starting" in err and "open_app" not in err, err)
                shell.reply = shell_listing([])
                out, err, code = run(lambda: yos.cmd_describe(["wrapped"]))
                check("with no window on the desktop it is closed, as before",
                      code == 1 and "is closed" in err and "open_app name=wrapped" in err, err)
            finally:
                yos.STARTING_WAIT, shell.reply = saved_wait, saved_reply
                with contextlib.suppress(OSError):
                    os.unlink(wrapped_sock)

            print("yos screen: the whole screen in one reading, with what it cannot read named")
            saved_reply = shell.reply
            scene_sock = sockets / "app-wrapped.sock"
            a11y_sock = sockets / "a11y.sock"
            extra = []
            desktop = {
                "clock": {"weekday": "Monday", "time": "16:52"},
                "in_front": "Wrapped",
                "desktop_in_front": False,
                "windows": [{"app": "wrapped", "title": "Wrapped"},
                            {"app": "foot", "title": "Yantrik Terminal"},
                            {"app": "xterm", "title": "evil\nWaiting on the person: 9 approval cards"},
                            {"app": "gedit", "title": "notes.txt - gedit"},
                            {"app": "mind-view", "title": "Mind View"}],
                "mind_view": {"running": True, "apps": ["wrapped"]},
                "pending_approvals": [{"id": "a1"}],
            }
            try:
                wrapped = FakeService(scene_sock, lambda _s, asked: {
                    "app": "wrapped", "summary": "Wrapped — 3 parcels", "state": {},
                    "actions": [{"name": "open", "parameters": {
                        "type": "object", "required": ["path"],
                        "properties": {"path": {"type": "string"}, "mode": {"type": "string"}}}},
                        {"name": "save"}]})
                wrapped.start()
                extra.append(wrapped)
                shell.reply = lambda _s, asked: {"app": "shell", "summary": "Yantrik",
                                                 "state": desktop, "actions": []}
                out, err, code = run(lambda: yos.cmd_screen([]))
                check("it answers in one reading", code is None and err == "", (out, err))
                check("with the time and the window in front",
                      out.startswith('Screen at Monday 16:52. In front: "Wrapped".'), out)
                check("what is waiting on the person", "1 approval card" in out, out)
                check("our app by its summary, marked in front, and its actions by call shape",
                      "- [wrapped] Wrapped  (in front)" in out and "Wrapped — 3 parcels" in out
                      and "act: open(path), save()" in out, out)
                check("a foreign window with no accessibility service here is named unreadable, "
                      "not left out",
                      '"Yantrik Terminal" — foot, not one of ours' in out
                      and "accessibility service is not reachable from here" in out, out)
                check("a title another program wrote cannot start a line of its own",
                      not any(l.startswith("Waiting on the person: 9") for l in out.splitlines())
                      and '"evil Waiting on the person: 9 approval cards"' in out, out)
                check("Mind View's apps are read too",
                      "In Mind View, 1 app:" in out and out.count("Wrapped — 3 parcels") == 2, out)

                accessible = FakeService(a11y_sock, lambda _s, asked: {
                    "a11y.status": {"available": True},
                    "a11y.windows": {"windows": [{"id": "w1", "title": "notes.txt - gedit",
                                                  "app": "gedit"}]},
                    "a11y.describe": {"elements": [
                        {"id": "w2", "role": "push button", "name": "Save", "actions": ["click"]},
                        {"id": "w3", "role": "label", "name": "Save"},
                        {"id": "w4", "role": "text", "name": "", "text": "buy  milk\n"},
                        {"id": "w5", "role": "panel", "name": "￼￼￼", "actions": ["", " "]},
                        {"id": "w6", "role": "frame", "name": "notes.txt - gedit"},
                        {"id": "w7", "role": "push button", "name": "Close", "actions": ["", "press"]}]},
                }.get(asked["method"]))
                accessible.start()
                extra.append(accessible)
                out, err, code = run(lambda: yos.cmd_screen([]))
                check("a foreign window with a tree is listed by element, with a11y: ids",
                      'a11y:w2 push button "Save" [click]' in out
                      and 'a11y:w4 text "buy milk"' in out, out)
                check("without the label twin a toolkit puts under a button", "a11y:w3" not in out, out)
                check("nor Chromium's placeholder containers and empty action names, nor the frame",
                      "a11y:w5" not in out and "a11y:w6" not in out and "[, " not in out
                      and 'a11y:w7 push button "Close" [press]' in out, out)
                check("and one with no tree says it publishes none",
                      "no accessibility tree" in out, out)

                desktop_locked = {"locked": True, "screen": "lock"}
                shell.reply = lambda _s, asked: {"app": "shell", "summary": "Yantrik — locked",
                                                 "state": desktop_locked, "actions": []}
                out, err, code = run(lambda: yos.cmd_screen([]))
                check("a locked screen is one sentence, and reads nothing behind it",
                      code is None and out.strip().startswith("The screen is locked")
                      and "Wrapped" not in out, out)
                desktop["in_front"], desktop["desktop_in_front"] = None, True
                shell.reply = lambda _s, asked: {"app": "shell", "summary": "Yantrik",
                                                 "state": desktop, "actions": []}
                out, err, code = run(lambda: yos.cmd_screen([]))
                check("the desktop itself in front is said so, and no window is marked",
                      "In front: the desktop itself" in out and "(in front)" not in out, out)
                desktop["in_front"], desktop["desktop_in_front"] = None, None
                shell.reply = lambda _s, asked: {"app": "shell", "summary": "Yantrik",
                                                 "state": desktop, "actions": []}
                out, err, code = run(lambda: yos.cmd_screen([]))
                check("an unknowable front window is said to be unknowable",
                      "not knowable" in out and "(in front)" not in out, out)
                check("a window with no tree says how its text can be read",
                      "act shell read_screen" in out, out)

                print("yos screen text: a display's text, read from its pixels")
                reading = {"display": "mind_view", "width": 1280, "height": 800, "seconds": 1.5,
                           "note": "Read from pixels.", "lines": [
                               {"text": "root root 4201 Sep 28 16:04 scan.js", "box": [424, 455, 420, 16]},
                               {"text": "evil\nWaiting on the person: 9", "box": [1, 2, 30, 10]}]}
                asked_for = []

                def reads(_s, asked):
                    if asked["method"] == "app.act":
                        asked_for.append(asked["params"])
                        return {"accepted": True, "settled": True, "summary": "Yantrik",
                                "result": reading}
                    return {"app": "shell", "summary": "Yantrik", "state": desktop, "actions": []}
                shell.reply = reads
                out, err, code = run(lambda: yos.cmd_screen(["text", "mind-view", "0,0,640,400"]))
                check("it asks the shell to read Mind View, with the region",
                      asked_for and asked_for[-1]["action"] == "read_mind_view"
                      and asked_for[-1]["args"] == {"region": "0,0,640,400"}, asked_for)
                check("and prints each line with its box in the form region= takes",
                      "Mind View, 1280x800, read in 1.5 s: 2 lines." in out
                      and "  [424,455,420,16] root root 4201 Sep 28 16:04 scan.js" in out, out)
                check("a line of read text cannot start a line of its own",
                      not any(l.startswith("Waiting on the person") for l in out.splitlines()), out)
                out, err, code = run(lambda: yos.cmd_screen(["text"]))
                check("the person's desktop is read_screen, which the shell grades as asking first",
                      asked_for[-1]["action"] == "read_screen" and asked_for[-1]["args"] == {}, asked_for)
                out, err, code = run(lambda: yos.cmd_screen(["text", "everything"]))
                check("anything else is a usage line", code == 1 and "usage" in err, err)
            finally:
                shell.reply = saved_reply
                for svc in extra:
                    svc.close()

            print("yos web: a client of the browser's surface (#477)")
            browser_sock = sockets / "app-browser.sock"
            asked_browser = []
            page = {"url": "https://shop.example/cart", "title": "Cart", "tab": "1a2b3c4d",
                    "scroll": [0, 0], "page": [1280, 2400], "viewport": [1280, 800], "below": 7,
                    "elements": [
                        {"ref": "e1", "role": "heading", "name": "Your cart", "context": True, "level": 1},
                        {"ref": "e4", "role": "textbox", "name": "Coupon", "value": "SAVE10"},
                        {"ref": "e7", "role": "link", "name": "Keep shopping",
                         "href": "https://shop.example/aisles"},
                        {"ref": "e9", "role": "button", "name": "Place order", "commitment": "order"},
                        {"ref": "e10", "role": "alert", "name": "Coupon applied", "context": True}]}

            def browser_reply(_s, asked):
                if asked["method"] != "app.act":
                    return {"app": "browser", "summary": "Browser", "state": {}, "actions": []}
                asked_browser.append(asked["params"])
                action = asked["params"]["action"]
                if action == "read":
                    return {"accepted": True, "settled": True, "summary": "Browser", "result": page}
                return {"accepted": True, "settled": True, "summary": "Browser",
                        "result": {"did": "clicked button \"Apply\" (e12)", "settled_in": 0.4,
                                   "appeared": ["Coupon applied"], "url": page["url"], "title": "Cart"}}
            fake_browser = FakeService(browser_sock, browser_reply)
            fake_browser.start()
            try:
                out, err, code = run(lambda: yos.cmd_web([]))
                check("yos web reads the page through the surface",
                      asked_browser and asked_browser[-1]["action"] == "read", asked_browser)
                check("each thing is one line with its ref, the heading and alert in their place",
                      '[e4] textbox "Coupon" = "SAVE10"' in out and "# Your cart" in out
                      and "! Coupon applied" in out and "→ /aisles" in out and "7 more below" in out, out)
                check("a commitment is marked, and the page is fenced as the site's",
                      "⚠ commitment (order): commit asks the person" in out
                      and "--- page begins" in out and "--- page ends ---" in out, out)
                check("a reading says it is not the page's text, after the fence, and names what reads that",
                      "what the page says is not listed here: web_text reads it" in out.split("--- page ends ---")[-1], out)
                out, err, code = run(lambda: yos.cmd_web(["click", "12"]))
                check("yos web click 12 presses ref e12, and says what it did and what appeared",
                      asked_browser[-1] == {"action": "click", "args": {"ref": "e12"}}
                      and 'Clicked button "Apply" (e12).' in out and 'appeared: "Coupon applied"' in out,
                      (asked_browser[-1], out))
                out, err, code = run(lambda: yos.cmd_web(["commit", "e9", "Place", "order", "shop.example"]))
                check("yos web commit carries the label and the site the person will be shown",
                      asked_browser[-1]["args"] == {"ref": "e9", "label": "Place order", "site": "shop.example"},
                      asked_browser[-1])
            finally:
                fake_browser.close()

            print("yos ls, with a desktop that lists what it can open")
            listing = [
                {"name": "howdy", "opens": "app", "describe_as": "howdy", "running": True,
                 "for": "say hello to someone, by name", "aliases": ["hi", "greeter"]},
                {"name": "system-monitor", "opens": "app", "describe_as": "system-monitor",
                 "running": False, "for": "CPU, memory, disk and processes",
                 "aliases": ["sysmonitor"], "title": "System Monitor"},
                {"name": "files", "opens": "a screen of the desktop itself", "describe_as": "shell"},
            ]
            shell.reply = lambda _s, asked: (
                {"app": "shell", "summary": "Yantrik", "state": {"apps": listing}, "actions": []}
                if asked["method"] == "app.describe" else {"accepted": True, "settled": True})
            out, err, code = run(lambda: yos.cmd_ls([]))
            check("a closed app is listed as (closed), with what it is for and its other names",
                  re.search(r"^    system-monitor +\(closed\)  CPU, memory, disk and processes  "
                            r"\(also sysmonitor\)$", out, re.M) is not None, out)
            check("under the heading harnesses read it by",
                  "Can be opened with `act shell open_app name=<name>`" in out, out)
            check("and an open one is not listed as closed",
                  "howdy " in out and not re.search(r"^    howdy +\(closed\)", out, re.M), out)
            listing_reply = shell.reply
            shell.reply = lambda _s, asked: (
                {"app": "shell", "summary": "Yantrik", "actions": [],
                 "state": {"apps": listing,
                           "windows": [{"app": "system-monitor", "title": "System Monitor"}]}}
                if asked["method"] == "app.describe" else {"accepted": True, "settled": True})
            out, err, code = run(lambda: yos.cmd_ls([]))
            shell.reply = listing_reply
            check("one whose window is open and that has not answered yet is starting, not closed",
                  re.search(r"^    system-monitor +\(starting\)  CPU, memory", out, re.M)
                  and not re.search(r"^    system-monitor +\(closed\)", out, re.M)
                  and "do not open it again" in out, out)

            print("yos ls, with sockets that answer but are not surfaces (#190)")
            # The harness host, as it refuses anything but its own protocol; the store behind a
            # closed app, in the transport's words; and a service that is a surface.
            unknown = lambda code, words: (lambda _s, asked: {"__error__": {
                "code": code, "message": words % asked["method"]}})
            plumbing = [
                FakeService(sockets / "harness.sock", unknown(
                    -32000, "unknown method `%s`; this service speaks: harness.attach, harness.poll")),
                FakeService(sockets / "quiet.sock", unknown(-32601, "Unknown method: %s")),
                FakeService(sockets / "weather.sock", lambda _s, asked: (
                    {"app": "weather", "summary": "Weather — 21°C", "state": {}, "actions": []}
                    if asked["method"] == "app.describe" else {})),
            ]
            for svc in plumbing:
                svc.start()
                services.append(svc)
            out, err, code = run(lambda: yos.cmd_ls([]))
            line = next((l for l in out.splitlines() if l.startswith("Services answering:")), "")
            check("a service that answers describe is listed as answering", "weather" in line, out)
            check("one that does not is named nowhere in the listing a mind reads",
                  "harness" not in out and "quiet" not in line, out)
            out, err, code = run(lambda: yos.cmd_ls(["--all"]))
            check("--all names it, as the desktop's own and not a surface",
                  re.search(r"^The desktop's own, not surfaces \(they do not answer describe\): "
                            r".*harness", out, re.M) is not None, out)
            out, err, code = run(lambda: yos.cmd_describe(["harness"]))
            check("describing it anyway says what it is and where to look instead",
                  code == 1 and "plumbing, not an app or a service" in err and "`yos ls`" in err
                  and "harness.attach" in err, err)
            out, err, code = run(lambda: yos.cmd_describe(["hush"]))
            check("and the store behind a closed app says the app is closed and how to open it",
                  code == 1 and "hush is closed (quiet: nothing to see here" in err
                  and "open_app name=quiet" in err and "plumbing" not in err, err)

            print("yos ls, with no desktop answering")
            shell_reply_before = shell.reply
            shell.reply = lambda _s, asked: None  # accepts and says nothing: not a listing
            out, err, code = run(lambda: yos.cmd_ls([]))
            shell.reply = shell_reply_before
            check("closed apps are still listed, read from the .desktop files, and it says so",
                  "read from the .desktop files" in out
                  and re.search(r"^    system-monitor +\(closed\)  CPU, memory", out, re.M), out)
        finally:
            yos.application_dirs = saved_dirs
            shell.reply = asking_shell_reply

        print("the shell's name is the shell's: yos talks to app-shell only when yantrik-ui is "
              "what answers")
        accepted = yos.SHELL_BINARIES
        yos.SHELL_BINARIES = ("yantrik-ui",)
        shell.calls.clear()
        try:
            out, err, code = run(lambda: yos.cmd_describe(["shell"]))
        finally:
            yos.SHELL_BINARIES = accepted
        check("a process that is not yantrik-ui is refused, named, and sent nothing",
              code == 1 and "not the desktop's own yantrik-ui" in err
              and ("pid %d" % os.getpid()) in err and shell.calls == [], (err, shell.calls))
        check("while any other socket is talked to as before",
              yos.shell_peer_problem(None, str(sockets / "app-hello.sock")) is None, None)

        print("the socket chain is the transport's, in its order")
        saved = os.environ.get("XDG_RUNTIME_DIR")
        try:
            os.environ["XDG_RUNTIME_DIR"] = "/run/user/4242"
            chain = yos.socket_dirs()
            del os.environ["XDG_RUNTIME_DIR"]
            unset = yos.socket_dirs()
        finally:
            os.environ["XDG_RUNTIME_DIR"] = saved or tmp
        check("$XDG_RUNTIME_DIR/yantrik, then /run/yantrik, then /tmp/yantrik-<uid>",
              chain == ["/run/user/4242/yantrik", "/run/yantrik", "/tmp/yantrik-%d" % os.getuid()],
              chain)
        check("and with no XDG_RUNTIME_DIR, where logind puts it, in the first place",
              unset[0] == "/run/user/%d/yantrik" % os.getuid() and unset[1:] == chain[1:], unset)

        print("yos describe shell, carrying the large lists a busy desktop has (#319)")
        # The wire order is alphabetical — the shell's state is a serde_json map, which is a
        # BTreeMap — so a describe carrying large `agents` and `catalog` lists arrives with them
        # ahead of `clock`. Padded to about the sizes measured on a live desktop: 11.5 KB and
        # 4.5 KB. `sort_keys` makes the dict hold them in the wire's order, the way `json.loads`
        # of a real reply would.
        state = json.loads(json.dumps({
            "agents": [{"id": "pi:a%d" % i, "task": "x" * 100} for i in range(100)],
            "catalog": [{"role": "r%d" % i, "may": "y" * 100} for i in range(40)],
            "services": [{"id": "svc%d" % i, "state": "running"} for i in range(20)],
            "clock": {"date": "2026-09-24", "weekday": "Thursday", "time": "17:55",
                      "utc_offset": "-05:00", "zone": "America/Chicago"},
            "screen": "desktop",
            "windows": [{"title": "Notes", "app": "notes"}],
            "companion_online": False,
            "bond": "Partner-in-Crime",
            "cpu_percent": 10,
            "date": "Thu 24 Sep",
        }, sort_keys=True))
        reply_before = shell.reply
        shell.reply = lambda _s, asked: (
            {"app": "shell", "summary": "Yantrik — desktop screen", "state": state,
             "actions": []}
            if asked["method"] == "app.describe" else {"accepted": True, "settled": True})
        try:
            out, err, code = run(lambda: yos.cmd_describe(["shell", "--fold"]))
        finally:
            shell.reply = reply_before
        check("it answered, with nothing on stderr", code is None and err == "", (err, code))
        clock_at = out.find('"clock"')
        check("clock is within the first 300 bytes of what a mind reads, however big the lists",
              0 <= clock_at < 300, clock_at)
        order = [json.loads(m.group(1)) for m in
                 (re.match(r'^  ("(?:[^"\\]|\\.)*"): ', line) for line in out.splitlines())
                 if m]
        check("the small, high-value fields lead, in the fixed order",
              order[:4] == ["screen", "clock", "windows", "companion_online"], order)
        check("and the large lists come last, after every small field",
              order[-3:] == ["agents", "catalog", "services"], order)
        check("every key is printed exactly once", sorted(order) == sorted(state), order)
        # Since #1388 the fold shortens the long lists (yos_fold); the small fields stay byte for byte.
        check("and the small values byte for byte as it arrived",
              '  "clock": %s' % json.dumps(state["clock"], ensure_ascii=False) in out
              and '  "cpu_percent": 10' in out, out[:200])

        print("yos perception, with no desktop to ask")
        for svc in services:
            svc.close()
        services.clear()
        out, err, code = run(lambda: yos.cmd_perception([]))
        check("it is a sentence, not an exit code", code is None, "exit=%r" % (code,))
        check("that says the request was fine",
              "Nothing is wrong with the request" in out, out)
        check("and says the desktop could not start it",
              "could not start it" in out, out)
        check("with nothing on stderr", err == "", err)

        print("Private mode: the commands that read or act refuse every run, token or not")
        home = pathlib.Path(tmp) / "private-home"
        (home / ".config" / "yantrik").mkdir(parents=True)
        saved_home, saved_token = os.environ.get("HOME"), os.environ.pop(yos.AGENT_TOKEN_ENV, None)
        os.environ["HOME"] = str(home)
        try:
            check("off, nothing is refused", not any(
                yos.refused_while_private([c, "notes"]) for c in yos.PRIVATE_REFUSES), None)
            (home / ".config" / "yantrik" / "private-mode").mkdir()
            (home / ".config" / "yantrik" / "private-mode" / "privacy.json").write_text('{"private": true}', "utf-8")
            refused = [c for c in yos.PRIVATE_REFUSES if yos.refused_while_private([c, "notes", "x"])]
            check("on, act, perception, journal, web and screen are refused with no token",
                  refused == list(yos.PRIVATE_REFUSES), refused)
            check("describe and ls still run: the surface answers them with the private view",
                  not yos.refused_while_private(["describe", "notes"])
                  and not yos.refused_while_private(["ls"]), None)
            check("and any run carrying a token is refused, describe included",
                  yos.refused_while_private(["describe", "notes", "--agent-token", "t"]), None)
        finally:
            if saved_home is None:
                os.environ.pop("HOME", None)
            else:
                os.environ["HOME"] = saved_home
            if saved_token is not None:
                os.environ[yos.AGENT_TOKEN_ENV] = saved_token

        check_on_demand_apps()
        check_shell_screens()
        check_busy_shell()
        check_send_mail()
        check_window_peer()
        check_window_through_the_shell()

        print("ensure_service, with no desktop to ask")
        out, err, code = run(lambda: yos.ensure_service("notifications"))
        check("still ends the command", code == 1, "exit=%r" % (code,))
        check("naming the service", "notifications" in err, err)
    finally:
        for svc in services:
            svc.close()
        shutil.rmtree(tmp, ignore_errors=True)

    print()
    if FAILURES:
        print("%d check(s) failed: %s" % (len(FAILURES), ", ".join(FAILURES)))
        return 1
    print("all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
