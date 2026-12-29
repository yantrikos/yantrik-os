#!/usr/bin/env python3
"""A page for the browser is asked about, a picture is not; after a private read both are (#2153, round 2).

    python3 deploy/yantrik-os/yos-mcp-selftest-raised.py

`files_open` of a web page can send what is written in it (an image address with the text in it opens a connection), so the
act declares that calls naming such a type are graded higher (`Action::raised_for_types`, printed by `yos describe --for-act` as
the `raised:` line) and that what it is given may leave the machine. The bridge reads both. The desktop is faked at the seams
`guard_act` reads.
"""
import importlib.util
import os
import sys
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
loader = SourceFileLoader("yosmcp_raised", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_raised", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)

FAILED = []
PURPOSE = "Open a file in the person's window. What it is given may leave this machine."
RAISED_LINE = "raised: files_open=path,name;.html,.htm,.xhtml,.svg,.xml;sensitive\n"
DESCRIBE = "take_backs: \nkinds: files_open=change\n" + RAISED_LINE + "surface: shell\n"


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


def run(mode, name, private):
    """guard_act in `mode` for `shell.files_open` of `name`, before or after a private read. Returns (refusal, cards, audit)."""
    cards = []

    def ask(app_, action_, grade, purpose_, bound, requester, must_ask=False):
        cards.append((app_, action_, grade))
        return True, "", "grant-1"

    def detail(app_, action_):
        mcp._LOCAL.take_backs, mcp._LOCAL.kinds, mcp._LOCAL.surface = mcp.facts(DESCRIBE)
        mcp._LOCAL.raised = mcp.raised(DESCRIBE)
        return "standard", PURPOSE

    seams = ("shell_state", "mind_mode", "machine_ceiling", "standing_rules", "action_detail", "ask_the_person", "shell_call",
             "sync_scope", "read_something", "seen_list")
    saved = {k: getattr(mcp, k) for k in seams}
    mcp.shell_state = lambda: {"mind_mode": {"kinds_not_declared": ["shell"]}}
    mcp.mind_mode = lambda s: (mode, [])
    mcp.machine_ceiling = lambda s: "dangerous"
    mcp.standing_rules = lambda s: []
    mcp.action_detail = detail
    mcp.ask_the_person = ask
    mcp.shell_call = lambda call, payload, timeout=None: ({"status": "not_needed"}, None)
    mcp.sync_scope = lambda: None
    mcp.read_something = lambda: private
    mcp.seen_list = lambda: ["the mail"]
    try:
        refusal, _, audit, _ = mcp.guard_act({"app": "shell", "action": "files_open", "args": {"path": name}})
    finally:
        for k, v in saved.items():
            setattr(mcp, k, v)
    return refusal, cards, audit


PAGE, PICTURE = "~/site/index.html", "~/site/photo.png"

# The line and what it means.
parsed = mcp.raised(DESCRIBE)
check("the raised line is read", parsed == {"files_open": (("path", "name"), (".html", ".htm", ".xhtml", ".svg", ".xml"), "sensitive")}, parsed)
check("no line, nothing raised", mcp.raised("take_backs: \nsurface: shell\n") == {})
check("a page is raised", mcp.raised_level(parsed, "files_open", {"name": "~/a/B.HTML"}, "standard") == "sensitive")
check("a picture is not", mcp.raised_level(parsed, "files_open", {"path": "~/a.png"}, "standard") == "standard")
check("it only raises", mcp.raised_level(parsed, "files_open", {"path": "~/a.html"}, "dangerous") == "dangerous")
check("another action is not touched", mcp.raised_level(parsed, "files_go", {"path": "~/a.html"}, "standard") == "standard")
check("a grade that is not on the ladder is not used", mcp.raised_level({"x": (("p",), (".a",), "huge")}, "x", {"p": "b.a"}, "standard") == "standard")

# Ask: a card for a page, none for a picture.
refusal, cards, _ = run("ask", PAGE, False)
check("ask: a page is a card", refusal is None and len(cards) == 1 and cards[0][2] == "sensitive", (refusal, cards))
refusal, cards, _ = run("ask", PICTURE, False)
check("ask: a picture needs none", refusal is None and not cards, (refusal, cards))

# Auto: a page runs and is written down; a picture runs.
refusal, cards, audit = run("auto", PAGE, False)
check("auto: a page runs, and is written down", refusal is None and not cards and audit, (refusal, cards, audit))
refusal, cards, audit = run("auto", PICTURE, False)
check("auto: a picture runs, unwritten", refusal is None and not cards and not audit, (refusal, cards, audit))

# After a private read: a card in Ask and Auto for both; Bypass runs both and writes them down.
for mode in ("ask", "auto"):
    for name in (PAGE, PICTURE):
        refusal, cards, _ = run(mode, name, True)
        check("%s after a private read: a card for %s" % (mode, name), refusal is None and len(cards) == 1, (refusal, cards))
for name in (PAGE, PICTURE):
    refusal, cards, audit = run("bypass_all", name, True)
    check("bypass after a private read: %s runs, marked" % name, refusal is None and not cards and audit, (refusal, cards, audit))
refusal, cards, audit = run("bypass_all", PICTURE, False)
check("bypass without a private read: a picture runs unasked, as every act does there", refusal is None and not cards, (refusal, cards, audit))

if FAILED:
    print("\n%d failed" % len(FAILED))
    sys.exit(1)
print("\nall passed")
