#!/usr/bin/env python3
"""The bridge asks by the kind an action declares, as the shell does (#1576).

    python3 deploy/yantrik-os/yos-mcp-selftest-kinds.py

`guard_act` reads the kind each action declares (`yos describe --for-act`'s `kinds:` line, from `Action::kind`):
read runs, a listed make with its take-back runs, every other make, change, send and delete asks in Ask me first.
`kind-vectors.json` holds this and `Modes::decide` to one answer. The desktop is faked at the seams `guard_act` reads.
"""
import importlib.util
import json
import os
import sys
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
loader = SourceFileLoader("yosmcp_kinds", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_kinds", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)

FAILED = []
MAKES = json.load(open(os.path.join(HERE, "make-vectors.json")))["make_list"]
VECTORS = json.load(open(os.path.join(HERE, "kind-vectors.json")))
PURPOSE = "Makes a new thing."


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


def run(mode, app, action, published, state, kind, grade, rules=(), surface=""):
    """guard_act in `mode` for `app.action`, whose `describe` lists the take-backs `published`.
    Returns the refusal, and the cards put up."""
    cards = []

    def ask(app_, action_, grade, purpose_, bound, requester, must_ask=False):
        cards.append((app_, action_))
        return True, "", "grant-1"

    def detail(app_, action_):
        mcp._LOCAL.take_backs = set(published)
        mcp._LOCAL.kinds = None if kind in (None, "absent") else {action: kind}
        mcp._LOCAL.surface = surface  # the id the app publishes, as `yos describe --for-act` prints it
        return grade, PURPOSE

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



STATE = {"mind_mode": {"make_list": MAKES, "kinds_not_declared": ["weather", "containers"]}}
for v in VECTORS["vectors"]:
    backs = [m["take_back"] for m in MAKES if (m["app"], m["action"]) == (v["app"], v["action"])] if v["take_back"] else []
    refusal, cards = run(v["mode"], v["app"], v["action"], backs, STATE, v["kind"], v["grade"])
    got = "refuse" if refusal and not cards else "ask" if cards else "run"
    check(v["id"], got == v["expect"], (got, refusal, cards))

# No kind published for an action in a declared table is a change: it asks in Ask me first.
refusal, cards = run("ask", "notes", "append", [], STATE, "change", "standard")
check("a change asks", len(cards) == 1, (refusal, cards))
# An alias reaches its app: `container-manager` is `containers`, as `yos` and the shell resolve it (review of #1584, finding 5).
refusal, cards = run("ask", "container-manager", "start", [], STATE, None, "standard", surface="containers")
check("an alias of an app on the list is left to its grade", refusal is None and not cards, (refusal, cards))
refusal, cards = run("ask", "Container_Manager", "start", [], STATE, None, "standard", surface="")
check("without the published id the alias is not matched, and asks (the old gap)", len(cards) == 1, (refusal, cards))
refusal, cards = run("ask", "notes-app-alias", "append", [], STATE, "absent", "standard", surface="notes")
check("an alias of an app off the list asks for a change", len(cards) == 1, (refusal, cards))
mcp_kinds = mcp.facts("take_backs: take_back_note\nkinds: new_note=make, append=change\n")
check("facts reads both lines", mcp_kinds == ({"take_back_note"}, {"new_note": "make", "append": "change"}, ""), mcp_kinds)
check("an absent kinds line is None", mcp.facts("take_backs: \n")[1] is None)
check("the last surface line is the id", mcp.facts("surface: a\ntake_backs: \nsurface: containers")[2] == "containers")
check("an action missing from a declared table is a change", mcp.by_kind({"a": "read"}, "notes", "b", (), False, STATE))
check("an unknown word asks", mcp.by_kind({"a": "tidy"}, "notes", "a", (), False, STATE))
check("an app that is not on the list and publishes no kind asks", mcp.by_kind(None, "notes", "a", (), False, STATE))
check("an app nobody listed asks", mcp.by_kind(None, "new-app", "a", (), False, STATE))
check("an app on the list is left to its grade", not mcp.by_kind(None, "weather", "a", (), False, STATE))
check("a list that could not be read exempts nothing", mcp.by_kind(None, "weather", "a", (), False, None))
check("a list that is not a list exempts nothing", mcp.by_kind(None, "weather", "a", (), False, {"mind_mode": {"kinds_not_declared": "weather"}}))

if FAILED:
    print("\n%d failed" % len(FAILED))
    sys.exit(1)
print("\nall passed")
