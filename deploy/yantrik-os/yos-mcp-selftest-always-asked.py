#!/usr/bin/env python3
"""The bridge asks what the shell's table says is always asked (#1379).

    python3 deploy/yantrik-os/yos-mcp-selftest-always-asked.py

`guard_act` read only the action's own sentence, so a browser `go` (graded `standard`, no sentence)
ran in `ask` with no card and was refused by the browser's dispatch. It now also reads
`always_asked(app, action)`, the one table, shipped beside the bridge as `yos_always_asked.py`.
The desktop is faked at the seams `guard_act` reads (the shell's state, the card, the app's
description); the decision and the argv are the bridge's own.
"""
import importlib.util
import os
import subprocess
import sys
import tempfile
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
loader = SourceFileLoader("yosmcp_always_asked", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_always_asked", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)

FAILED = []
URL = "https://example.com/"
NO_SENTENCE = "Does a thing. It can be run at any time."


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


def read(path):
    with open(path, "rb") as fh:
        return fh.read()


def run(mode, app, action, args, purpose=NO_SENTENCE):
    """guard_act in `mode`, on an app whose description says `purpose`. Returns what it returned
    and the cards put up (each the arguments `ask_the_person` was given) and the audit calls."""
    cards, calls = [], []

    def ask(app_, action_, grade, purpose_, bound, requester, must_ask=False):
        cards.append({"app": app_, "action": action_, "args": bound, "must_ask": must_ask})
        return True, "", "grant-1"

    def call(name, payload, timeout=None):
        calls.append(name)
        return {"status": "not_needed"}, None

    saved = {k: getattr(mcp, k) for k in ("shell_state", "mind_mode", "machine_ceiling", "standing_rules",
             "action_detail", "carries_private", "ask_the_person", "shell_call")}
    mcp.shell_state = lambda: {"mind_mode": {"kinds_not_declared": ["browser", "shell"]}}  # apps still on the shell's list (#1576)
    mcp.mind_mode = lambda state: (mode, [])
    mcp.machine_ceiling = lambda state: "dangerous"
    mcp.standing_rules = lambda state: []
    mcp.action_detail = lambda a, b: ("standard", purpose)
    mcp.carries_private = lambda *a, **k: ""
    mcp.ask_the_person = ask
    mcp.shell_call = call
    try:
        out = mcp.guard_act({"app": app, "action": action, "args": dict(args)})
    finally:
        for k, v in saved.items():
            setattr(mcp, k, v)
    return out, cards, calls


for mode in ("ask", "auto"):
    for name in ("browser", "chromium", "app-browser", "App Browser"):
        (refusal, note, audit, grant), cards, _ = run(mode, name, "go", {"url": URL})
        check("browser go as %r in %s asks, carries the address and returns the grant" % (name, mode),
              refusal is None and len(cards) == 1 and grant == "grant-1"
              and URL in str(cards[0]["args"]), (refusal, cards, grant))
    (refusal, _, _, grant), cards, _ = run(mode, "browser", "click", {"selector": "a"})
    check("browser click in %s asks too" % mode, len(cards) == 1 and grant == "grant-1", cards)
    (refusal, _, audit, grant), cards, _ = run(mode, "browser", "read", {})
    check("browser read in %s runs with no card" % mode, not cards and refusal is None and grant is None, cards)
    (refusal, _, audit, grant), cards, _ = run(mode, "shell", "send_mail", {"to": "x"})
    check("shell send_mail in %s asks although its description lacks the sentence" % mode,
          len(cards) == 1 and grant == "grant-1", cards)

(refusal, _, audit, grant), cards, _ = run("bypass_all", "browser", "go", {"url": URL})
check("bypass_all: browser go raises no card, runs and is audited",
      refusal is None and not cards and grant is None and audit and audit["mode"] == "bypass_all"
      and audit["action"] == "go", (refusal, cards, audit))
(refusal, _, audit, grant), cards, _ = run("bypass_all", "shell", "send_mail", {"to": "x"})
check("bypass_all: send_mail raises no card and is audited", not cards and refusal is None and audit, (cards, audit))
(refusal, _, audit, grant), cards, _ = run("bypass_all", "browser", "read", {})
check("bypass_all: a browser read raises no card; Bypass writes down everything above a read, so this is recorded (#1687)",
      not cards and audit is not None and audit["mode"] == "bypass_all", (cards, audit))
(refusal, _, _, _), cards, _ = run("ask", "browser", "go", {"url": URL}, purpose="x. " + mcp.ALWAYS_ASKS)
check("the description's own sentence still asks", len(cards) == 1, cards)

# One table: the copy the bridge ships with is the SDK's file, byte for byte.
check("yos_always_asked.py is a byte copy of the SDK's always_asked.py",
      read(os.path.join(HERE, "yos_always_asked.py"))
      == read(os.path.join(ROOT, "sdk", "python", "yantrik_surface", "always_asked.py")))
for script in ("build-release.sh", "deploy-to-vm.sh"):
    check("%s ships yos_always_asked.py" % script, "yos_always_asked.py" in open(os.path.join(HERE, script)).read())
check("the bridge holds no second list of the shell's always-asked actions",
      "allow_background_research" not in open(os.path.join(HERE, "yos-mcp")).read())
# The second look probes and dispatches separately. Neither is allowed
# to reach the interactive approval path, even if the desktop changed.
from unittest.mock import patch

def review_checks():
    state = {"mind_mode": {"mode": "bypass_all", "kinds_not_declared": ["shell"]},
             "tool_permission": "dangerous"}
    calls, sent, cards = [], [], []
    tool = mcp.AGENT_BY_NAME["run_command"]
    args = {"command": "printf sample"}
    def shell(name, payload, timeout=None):
        calls.append((name, payload))
        if name == "check_command":
            return ({"status": "not_needed" if payload["dispatch"] else "would_run"}, None)
        return {}, None

    def no_card(*a, **kw):
        cards.append(a)
        raise AssertionError("unexpected card")

    def fake_yos(argv, *a, **kw):
        import subprocess
        if "act" in argv:
            sent.append(argv)
        return subprocess.CompletedProcess(argv, 0, "{}", "")

    def allowed():
        return mcp.review_command(tool, args, True)[0]

    def dispatch():
        return mcp.review_command(tool, args, False)[1][0]

    with patch.multiple(mcp, AGENT_TOKEN="test", private_now=lambda: False, refresh_agent_token=lambda: None,
                        shell_state=lambda: state, action_detail=lambda *a: ("sensitive", NO_SENTENCE),
                        requester_name=lambda *a: "test", own_agent=lambda: "test", shell_call=shell,
                        ask_the_person=no_card, yos=fake_yos, run_yos=fake_yos, in_process=lambda *a: None,
                        effective_args=lambda a: a["args"], carries_private=lambda *a: "", CEILING_SET=False):
        check("review probe is read only", allowed() and not sent and [c[0] for c in calls if c[0] != "taint_scope"] == ["check_command"]
              and calls[-1][1]["dispatch"] is False, calls)
        replies = []
        with patch.object(mcp, "reply", side_effect=lambda _, result: replies.append(result)):
            mcp.serve_call(1, tool, args, "yantrik/wouldRun")
            state["mind_mode"]["mode"] = "ask"
            mcp.serve_call(2, tool, args, "yantrik/callUnasked")
        check("RPC returns a boolean and a hard stop after a mode change",
              replies[0] == {"would_run": True} and replies[1]["isError"]
              and replies[1]["content"][0]["text"].startswith("NOT RUN:"))
        check("mode changed after probe, dispatch skipped", dispatch().startswith("NOT RUN:") and not sent and not cards)
        check("ask cannot be probed as runnable", not allowed())

        def asks(call=tool, given=args):
            got = []
            with patch.object(mcp, "reply", side_effect=lambda _, result: got.append(result)):
                mcp.serve_call(3, call, given, "yantrik/wouldRun")
            return got[0].get("asks", False)

        before = len([c for c in calls if c[0] not in ("taint_scope", "check_command")])
        check("a card is told from a refusal: in ask mode it says so", asks() is True)
        check("saying so asks nobody and runs nothing",
              not cards and not sent and len([c for c in calls if c[0] not in ("taint_scope", "check_command")]) == before, calls)
        state["mind_mode"]["mode"] = "plan"
        check("plan mode refuses, no card", asks() is False)
        state["mind_mode"]["mode"] = "ask"
        with patch.object(mcp, "machine_ceiling", return_value="safe"):
            check("above the machine's limit it is refused, no card", asks() is False)
        with patch.object(mcp, "shell_state", return_value={}):
            check("a state nobody could read says nothing of a card", asks() is False)
        with patch.object(mcp, "private_now", return_value=True):
            asks_when_private = mcp.review_command(tool, args, True)
            check("private mode says nothing of a card, also after one that did", asks_when_private[0] is False and mcp._CALL.asks is False)
        state["mind_mode"]["mode"] = "bypass_all"
        with patch.object(mcp, "shell_call", return_value=(None, "unsupported")):
            check("old or unavailable shell refuses both", not allowed() and dispatch().startswith("NOT RUN:") and not sent)
        with patch.object(mcp, "shell_call", return_value=({"status": "would_run"}, None)):
            check("a probe answer never serves as a dispatch decision", dispatch().startswith("NOT RUN:") and not sent)
        with patch.object(mcp, "shell_state", return_value={}):
            check("missing policy refuses", not allowed())
        with patch.object(mcp, "private_now", return_value=True):
            check("private mode refuses", not allowed() and not mcp.review_command(tool, args, False)[0])
        with patch.multiple(mcp, CEILING_SET=True, CEILING="safe"):
            check("the harness cap still applies", not allowed())
        check("a reviewer cannot ask for unrelated tools", not mcp.review_command(mcp.BY_NAME["os_act"], args, False)[0])
        check("no empty command", not mcp.review_command(tool, {}, True)[0])
        check("no malformed command", not mcp.review_command(tool, {"command": 7}, True)[0])
        with patch.object(mcp, "AGENT_TOKEN", ""):
            check("no detached review", not allowed())
        check("per-worker flag reset", mcp._CALL.review is None)
        dispatch()
        check("dispatch consulted the shell again and ran once without asking",
              any(name == "check_command" and data["dispatch"] for name, data in calls)
              and len([argv for argv in sent if "agent_run" in argv and "--no-ask" in argv]) == 1 and not cards, (calls, sent))

review_checks()
sys.exit(1 if FAILED else 0)
