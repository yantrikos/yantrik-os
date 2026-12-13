#!/usr/bin/env python3
"""The bridge asks for a listed make whose app publishes no take-back, as the shell does (#1554).

    python3 deploy/yantrik-os/yos-mcp-selftest-makes.py

`guard_act` reads the make list the shell publishes (`mind_mode.make_list`, from `make_list::MAKES`) and the
take-backs the app's own `describe` lists (`take_backs`). A listed make whose app does not list its take-back
asks in `ask` and `auto`, as `Modes::decide` does with `Declared.take_back` false; `make-vectors.json` holds both
deciders to the same answer. The desktop is faked at the seams `guard_act` reads, as in the always-asked selftest.
"""
import importlib.util
import json
import os
import sys
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
loader = SourceFileLoader("yosmcp_makes", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_makes", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)

FAILED = []
VECTORS = json.load(open(os.path.join(HERE, "make-vectors.json")))
PURPOSE = "Makes a new thing."


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


def run(mode, app, action, published, state, rules=()):
    """guard_act in `mode` for `app.action`, whose `describe` lists the take-backs `published`.
    Returns the refusal, and the cards put up."""
    cards = []

    def ask(app_, action_, grade, purpose_, bound, requester, must_ask=False):
        cards.append((app_, action_))
        return True, "", "grant-1"

    def detail(app_, action_):
        mcp._LOCAL.take_backs = set(published)
        mcp._LOCAL.kinds = {action_: "make" if any((m["app"], m["action"]) == (app_, action_) for m in VECTORS["make_list"]) else "read"}  # the kind rule is kind-vectors.json's; here only the take-back is under test
        return "standard", PURPOSE

    saved = {k: getattr(mcp, k) for k in ("shell_state", "mind_mode", "machine_ceiling", "standing_rules",
             "action_detail", "carries_private", "ask_the_person", "shell_call")}
    mcp.shell_state = lambda: state
    mcp.mind_mode = lambda s: (mode, list(rules))
    mcp.machine_ceiling = lambda s: "dangerous"
    mcp.standing_rules = lambda s: []
    mcp.action_detail = detail
    mcp.carries_private = lambda *a, **k: ""
    mcp.ask_the_person = ask
    mcp.shell_call = lambda name, payload, timeout=None: ({"status": "not_needed"}, None)
    try:
        refusal, _, _, _ = mcp.guard_act({"app": app, "action": action, "args": {}})
    finally:
        for k, v in saved.items():
            setattr(mcp, k, v)
    return refusal, cards


STATE = {"mind_mode": {"make_list": VECTORS["make_list"]}}
for v in VECTORS["vectors"]:
    published = [v["take_back"] and next(m["take_back"] for m in VECTORS["make_list"] if (m["app"], m["action"]) == (v["app"], v["action"]))] if v["take_back"] else []
    rules = [(v["app"], v["action"])] if v.get("rule") else []
    refusal, cards = run(v["mode"], v["app"], v["action"], published, STATE, rules)
    got = "refuse" if refusal and not cards else "ask" if cards else "run"
    check(v["id"], got == v["expect"], (got, refusal, cards))

# The shell's list unreadable, absent, empty, short or malformed: every listed make asks in ask and auto, whatever the app's
# own `take_backs` say (a shell the bridge could not read promises no Take back); Bypass runs it.
SHORT = {"mind_mode": {"make_list": VECTORS["make_list"][:2]}}
UNTRUSTED = {
    "state is None": None, "no state": {}, "no make_list": {"mind_mode": {}}, "empty list": {"mind_mode": {"make_list": []}},
    "entry that is not a dict": {"mind_mode": {"make_list": ["notes.new_note", 7]}}, "list missing a make": SHORT,
    "list that is not a list": {"mind_mode": {"make_list": "all of them"}},
}
for why, state in UNTRUSTED.items():
    for mode in ("ask", "auto", "bypass_all"):
        for entry in VECTORS["make_list"]:
            for published in ([], [entry["take_back"]]):
                refusal, cards = run(mode, entry["app"], entry["action"], published, state)
                got = "ask" if cards else "run"
                expect = "run" if mode == "bypass_all" else "ask"
                check("unread (%s)/%s/%s.%s/published=%s" % (why, mode, entry["app"], entry["action"], bool(published)), got == expect, (got, refusal))
    # And off the list nothing changes, whatever the shell said.
    refusal, cards = run("ask", "notes", "append", [], state)
    check("unread (%s): an action off the list is not asked about" % why, refusal is None and not cards, (refusal, cards))

# Off the list: nothing changes, whatever the app publishes.
for published in ([], ["take_back_note"]):
    refusal, cards = run("ask", "notes", "append", published, STATE)
    check("an action off the list is never asked for want of a take-back (%s)" % published, refusal is None and not cards, (refusal, cards))

# Another make's take-back does not back this one; a session rule would answer it like any card.
refusal, cards = run("ask", "notes", "new_note", ["take_back_event"], STATE)
check("another make's take-back does not back new_note", len(cards) == 1, (refusal, cards))

if FAILED:
    print("\n%d failed" % len(FAILED))
    sys.exit(1)
print("\nall passed")
