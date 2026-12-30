#!/usr/bin/env python3
"""A page for the browser is asked about, a picture is not; after a private read only the page is (#2153, rounds 2 and 3).

    python3 deploy/yantrik-os/yos-mcp-selftest-raised.py

`files_open` of a web page can send what is written in it (an image address with the text in it opens a connection), so the
act declares that calls naming such a type, in any argument and however the file is spelled, are graded higher
(`Action::raised_for_types`, printed by `yos describe --for-act` as the `raised:` line); such a call also says that what it is given
may leave the machine, and a call that names a picture, a PDF or a file of our own apps does not. The bridge reads the line, and
the same table of calls the Rust readers are tested against (`yantrik-ipc-contracts/src/raised_calls.json`). The desktop is faked
at the seams `guard_act` reads.
"""
import importlib.util
import json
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
PURPOSE = "Open a file in the person's window."
RAISED_LINE = "raised: files_open=.html,.htm,.svg;sensitive\n"
TABLE = json.load(open(os.path.join(HERE, "..", "..", "crates", "yantrik-ipc-contracts", "src", "raised_calls.json")))
DESCRIBE = "take_backs: \nkinds: files_open=change\n" + RAISED_LINE + "surface: shell\n"


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


def run(mode, name, private):
    """guard_act in `mode` for `shell.files_open` of `name` (a path, or the arguments, as an object or as text), before or after a
    private read. Returns (refusal, cards, audit)."""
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
        refusal, _, audit, _ = mcp.guard_act({"app": "shell", "action": "files_open", "args": {"path": name} if isinstance(name, str) and not name.startswith("{") else name})
    finally:
        for k, v in saved.items():
            setattr(mcp, k, v)
    return refusal, cards, audit


PAGE, PICTURE = "~/site/index.html", "~/site/photo.png"
SPLIT = {"path": "~/site", "name": "index.html"}   # the page named by a folder and a name
SLASH = "~/site/index.html/"

# The line and what it means.
parsed = mcp.raised(DESCRIBE)
check("the raised line is read", parsed == {"files_open": ((".html", ".htm", ".svg"), "sensitive")}, parsed)
check("the table names the types the line names", tuple(TABLE["types"]) == parsed["files_open"][0], TABLE["types"])
check("no line, nothing raised", mcp.raised("take_backs: \nsurface: shell\n") == {})
for call in TABLE["calls"]:
    for how, given in (("as an object", call["args"]), ("as text", json.dumps(call["args"]))):
        got = mcp.raised_level(parsed, "files_open", mcp.sent_args({"args": given}), "standard")
        check("the table, %s: %s" % (how, call["say"]), got == ("sensitive" if call["raised"] else "standard"), got)
    said = mcp.raised_purpose(parsed, "files_open", mcp.sent_args({"args": call["args"]}), PURPOSE)
    check("the table, what leaves the machine: " + call["say"], mcp.leaves_machine(said) == call["raised"], said)
check("it only raises", mcp.raised_level(parsed, "files_open", {"path": "~/a.html"}, "dangerous") == "dangerous")
check("another action is not touched", mcp.raised_level(parsed, "files_go", {"path": "~/a.html"}, "standard") == "standard")
check("a grade that is not on the ladder is not used", mcp.raised_level({"x": ((".a",), "huge")}, "x", {"p": "b.a"}, "standard") == "standard")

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

# After a private read: a card in Ask and Auto for a page; Bypass runs it and writes it down.
for mode in ("ask", "auto"):
    refusal, cards, _ = run(mode, PAGE, True)
    check("%s after a private read: a card for the page" % mode, refusal is None and len(cards) == 1, (refusal, cards))
refusal, cards, audit = run("bypass_all", PAGE, True)
check("bypass after a private read: the page runs, marked", refusal is None and not cards and audit, (refusal, cards, audit))
refusal, cards, audit = run("bypass_all", PICTURE, False)
check("bypass without a private read: a picture runs unasked, as every act does there", refusal is None and not cards, (refusal, cards, audit))

# The ways of naming the page that went past the card (round 3): in Ask, each is a card.
for how, name in (("a folder and a name", SPLIT), ("a slash after it", SLASH), ("arguments sent as text", '{"path": "~/site/index.html"}')):
    refusal, cards, _ = run("ask", name, False)
    check("ask: a page named by %s is a card" % how, refusal is None and len(cards) == 1 and cards[0][2] == "sensitive", (refusal, cards))
    refusal, cards, _ = run("auto", name, False)
    check("auto: a page named by %s runs and is written down" % how, refusal is None and not cards, (refusal, cards))

# A picture and a PDF send nothing: no card after a private read, and no sentence that they may leave.
for mode in ("ask", "auto"):
    for name in (PICTURE, "~/site/manual.pdf"):
        refusal, cards, _ = run(mode, name, True)
        check("%s after a private read: %s needs no card" % (mode, name), refusal is None and not cards, (refusal, cards))
for name in (PICTURE, "~/site/manual.pdf"):
    refusal, cards, audit = run("bypass_all", name, True)
    check("bypass after a private read: %s is not marked as leaving" % name, refusal is None and not cards, (refusal, cards, audit))

if FAILED:
    print("\n%d failed" % len(FAILED))
    sys.exit(1)
print("\nall passed")
