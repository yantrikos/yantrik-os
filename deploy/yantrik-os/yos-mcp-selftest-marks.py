#!/usr/bin/env python3
"""A read through `os_act` leaves a mark, unless its action is on the short list that does not (#2056).

    python3 deploy/yantrik-os/yos-mcp-selftest-marks.py

The conversation's mark (`saw_private`) is what makes a command, a hand-off, an address and a send ask more strictly. It used
to be set by a list of what was private (`PRIVATE_ACT_SURFACES`, which named only `calendar`), so a note, a file, a mail or a page read through
`os_act` left nothing. Now every action marks, and the bridge's `LEAVES_NO_MARK` names the few that do not, each with its
reason; an action nobody thought of marks. This drives the real `run_tool` and `guard_act`, the desktop faked at the seams
they read, and holds the list to the apps' own tables: the actions their source declares.
"""
import importlib.util
import json
import os
import re
import sys
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
loader = SourceFileLoader("yosmcp_marks", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_marks", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)

FAILED = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


ANSWER = "Done.\naccepted: True, settled: True\nstate: {\"title\":\"Dentist\"}\n(more state: `yos describe %s`)"
DESK = {"fails": False, "calls": [], "answer": ANSWER, "error": "yos: broken"}


def run_yos(argv, timeout, **kw):
    """The desktop's answer to `yos act <app> <action>`: what `yos` prints, with the app's state after it."""
    DESK["calls"].append(argv)
    if DESK["fails"]:
        return mcp._Ran(1, "", DESK["error"])
    answer = DESK["answer"]
    return mcp._Ran(0, answer % (argv[2] if len(argv) > 2 else "app") if "%s" in answer else answer, "")


def forget():
    """A conversation that has read nothing."""
    del mcp._SAW_PRIVATE[:]
    del mcp._UNMARKED[:]
    DESK["fails"] = False
    DESK["calls"] = []
    DESK["answer"] = ANSWER
    DESK["error"] = "yos: broken"


REAL_GUARD = mcp.guard_act
REAL_MODE = mcp.mind_mode
mcp.run_yos = run_yos
mcp.guard_act = lambda args, wire=None: (None, "", None, None)   # the grade and the mode are other selftests'
mcp.shell_state = lambda: {}
mcp.shell_call = lambda name, payload, timeout=None: ({}, None)   # the desktop keeps no scope for this caller
mcp.TAINT_OFF = False
mcp._TOKENLESS_ACT_FOR_TESTS = True   # a bridge with no agent token, as every selftest of this directory runs it


def act(app, action, args=None):
    """One `os_act` that went through, with the answer a mind reads."""
    text, failed = mcp.run_tool(mcp.BY_NAME["os_act"], {"app": app, "action": action, "args": args or {}})
    return text


def marks(app, action, args=None, fails=False, answer=None, error=None):
    """What one act leaves in a conversation that had read nothing, and the answer."""
    forget()
    DESK["fails"] = fails
    DESK["answer"] = answer or ANSWER
    DESK["error"] = error or DESK["error"]
    text = act(app, action, args)
    return list(mcp._SAW_PRIVATE), text


def card_for(app, action, args=None, rule=True):
    """Does `guard_act` put a card to the person for this act, in Ask me first with a session rule that covers it, in a
    conversation as it stands? The taint's card is the one a rule cannot answer."""
    cards = []

    def ask(app_, action_, grade, purpose, bound, requester, must_ask=False):
        cards.append(must_ask)
        return True, "", "grant-1"

    saved = {k: getattr(mcp, k) for k in ("mind_mode", "machine_ceiling", "standing_rules", "action_detail", "ask_the_person")}
    mcp.mind_mode = lambda s: ("ask", [(app, action)] if rule else [])
    mcp.machine_ceiling = lambda s: "dangerous"
    mcp.standing_rules = lambda s: []
    mcp.action_detail = lambda a, b: ("sensitive", "Hands work to another mind.")
    mcp.ask_the_person = ask
    try:
        REAL_GUARD({"app": app, "action": action, "args": args or {}})
    finally:
        for k, v in saved.items():
            setattr(mcp, k, v)
    return bool(cards) and cards[0] is True


# 1. What was read through `os_act` and left nothing before.
for app, action, args in (("notes", "read_notes", {}), ("notes", "open_note", {"title": "x"}), ("editor", "open", {"path": "~/a"}),
                          ("editor", "read", {}), ("email", "open_message", {"id": "1"}), ("email", "search", {"query": "x"}),
                          ("documents", "show", {}), ("spreadsheet", "get_range", {"range": "A1"})):
    seen, text = marks(app, action, args)
    check("%s.%s leaves a mark" % (app, action), seen == ["%s.%s" % (app, action)], seen)

# 2. The mark is what asks. After a note, a file or a mail was read, a command a session rule covers, and a hand-off, ask.
for app, action, args in (("notes", "read_notes", {}), ("editor", "open", {"path": "~/a"}), ("email", "search", {"query": "x"})):
    for sink, sink_args in (("agent_run", {"command": "ls"}), ("hand_off", {"role": "reviewer", "task": "t"})):
        forget()
        check("before anything was read, %s under a session rule is not a card" % sink, not card_for("shell", sink, sink_args))
        act(app, action, args)
        check("after %s.%s, %s under a session rule is a card" % (app, action, sink), card_for("shell", sink, sink_args))

# 3. What a mind made or did that holds nothing of the person's leaves none, and its answer carries no state.
for app, action, args in (("notes", "new_note", {"title": "Groceries"}), ("shell", "set_volume", {"level": 25}),
                          ("shell", "open_app", {"name": "notes"})):
    seen, text = marks(app, action, args)
    check("%s.%s leaves no mark" % (app, action), seen == [], seen)
    check("and its answer holds no state", "state: " not in text and "(more state: " not in text and "accepted: True, settled: True" in text, text)
    check("and the card for a command under a session rule is the one it was",
          not card_for("shell", "agent_run", {"command": "ls"}))

# 4. A read that failed saw nothing.
for app, action, args in (("notes", "read_notes", {}), ("email", "search", {"query": "x"})):
    seen, text = marks(app, action, args, fails=True)
    check("a failed %s.%s leaves no mark" % (app, action), seen == [], seen)

# 5. The calendar marks as it did, a name folded as it always was, and an act that went through only.
for spelling in ("calendar", "app-calendar", "Calendar"):
    seen, text = marks(spelling, "list_events")
    check("%s.list_events marks as calendar.list_events" % spelling, seen == ["calendar.list_events"], seen)
check("the calendar's own make still marks, and its answer still holds no state",
      marks("calendar", "add_event", {"title": "x"})[0] == ["calendar.add_event"])

# 6. The browser's tools that bring a page's words mark.
for tool in ("web_read", "web_text", "web_find", "web_console", "web_go"):
    forget()
    mcp.run_browser_tool(mcp.BY_NAME[tool], {"words": "x", "url": "https://example.com/"})
    check("%s leaves a mark" % tool, any(m.startswith("browser.") for m in mcp._SAW_PRIVATE), mcp._SAW_PRIVATE)

# 7. Whatever the screen reads and the shell's own marks did before they still do, once.
for app, action in (("shell", "read_screen"), ("shell", "files_look")):
    seen, text = marks(app, action)
    check("%s.%s marks once" % (app, action), seen == ["shell.%s" % action], seen)

# 7a. A page that was read is a mark, and the browser's own acts keep their card (marks 2, 1). It counts for a command, a
# hand-off, an address, a send and a calendar correction; it does not count for the refusal of typing and clicking in a page.
PAGE_LINE = "A page was read in this conversation."
TYPE = ("browser", "type", {"ref": 1, "text": "weather in Dallas"})
CLICK = ("browser", "click", {"ref": 2})


def asked(app, action, args, mode):
    """What `guard_act` does for this act in this mode, in the conversation as it stands: the refusal, and the cards it put
    (whether it had to ask whatever the mode, and the words on the card)."""
    cards = []

    def ask(app_, action_, grade, purpose, bound, requester, must_ask=False):
        cards.append((must_ask, purpose))
        return True, "", "grant-1"

    saved = {k: getattr(mcp, k) for k in ("mind_mode", "machine_ceiling", "standing_rules", "action_detail", "ask_the_person")}
    mcp.mind_mode = lambda s: (mode, [])
    mcp.machine_ceiling = lambda s: "dangerous"
    mcp.standing_rules = lambda s: []
    mcp.action_detail = lambda a, b: ("sensitive", "Puts words into a page.")
    mcp.ask_the_person = ask
    try:
        refusal = REAL_GUARD({"app": app, "action": action, "args": args})[0]
    finally:
        for k, v in saved.items():
            setattr(mcp, k, v)
    return refusal, cards


def reads_page():
    forget()
    mcp.run_browser_tool(mcp.BY_NAME["web_go"], {"url": "https://example.com/"})
    mcp.run_browser_tool(mcp.BY_NAME["web_read"], {})


for mode in ("ask", "auto"):
    for app, action, args in (TYPE, CLICK):
        reads_page()
        refusal, cards = asked(app, action, args, mode)
        check("after a page was read, %s.%s in %s is not refused" % (app, action, mode), refusal is None, refusal)
        check("and it is a card that says a page was read", len(cards) == 1 and PAGE_LINE in cards[0][1], cards)
    reads_page()
    refusal, cards = asked("browser", "go", {"url": "https://other.example/"}, mode)
    check("after a page was read, a new address in %s is a card, not a refusal" % mode, refusal is None and len(cards) == 1 and cards[0][0] is True, (refusal, cards))
    forget()
    refusal, cards = asked(*TYPE, mode)
    check("with nothing read, the card for typing does not say a page was read", not any(PAGE_LINE in c[1] for c in cards), cards)
    for read_app, read_action, read_args in (("notes", "read_notes", {}), ("editor", "open", {"path": "~/a"})):
        forget()
        act(read_app, read_action, read_args)
        text, failed = mcp.run_tool(mcp.BY_NAME["web_type"], {"ref": 1, "text": "x"})
        check("after %s.%s, typing into a page in %s is refused, as it was" % (read_app, read_action, mode), text.startswith("REFUSED") and "private state" in text, text)
reads_page()
act("notes", "read_notes", {})
check("a note read after a page: typing is refused, and the page is in the list", mcp.taint_refusal("web_type", {"text": "x"}) is not None)
text, failed = mcp.run_tool(mcp.BY_NAME["web_type"], {"ref": 1, "text": "x"})
check("through the tool too", text.startswith("REFUSED") and "notes.read_notes" in text, text)
reads_page()
check("through the tool, a page alone does not refuse typing", not mcp.run_tool(mcp.BY_NAME["web_type"], {"ref": 1, "text": "x"})[0].startswith("REFUSED"))
for sink, sink_args in (("agent_run", {"command": "ls"}), ("hand_off", {"role": "reviewer", "task": "t"})):
    reads_page()
    check("after a page was read, %s under a session rule is a card" % sink, card_for("shell", sink, sink_args))
forget()
mcp.mind_mode = lambda s: ("bypass_all", [])
check("in full bypass nothing is refused or asked after a page", mcp.taint_refusal("web_type", {"text": "x"}) is None)
del mcp.mind_mode
mcp.mind_mode = REAL_MODE

# 7b. What a correction counts (marks 2, 5): what a mind made or did that holds nothing of the person's does not, a read does.
for app, action, args in (("notes", "new_note", {"title": "x"}), ("shell", "open_app", {"name": "notes"})):
    marks(app, action, args)
    check("after %s.%s, a calendar correction is not tainted" % (app, action), not mcp.correction_tainted("calendar", "update_own_event"))
for app, action, args in (("notes", "read_notes", {}), ("editor", "open", {"path": "~/a"}), ("email", "search", {"query": "x"})):
    marks(app, action, args)
    check("after %s.%s, a calendar correction is a card" % (app, action), mcp.correction_tainted("calendar", "update_own_event"))
reads_page()
check("after a page was read, a calendar correction is a card", mcp.correction_tainted("calendar", "update_own_event"))
check("the calendar's make and correction still mark under that spelling, with the app's state left out",
      marks("calendar", "update_own_event", {"id": "1"})[0] == ["calendar.update_own_event"]
      and "state:" not in act("calendar", "add_event", {"title": "x"}) and "accepted: True" in act("calendar", "add_event", {"title": "x"}))

# 7c. A refusal that comes from an app carries its words and marks as a successful act does; one that comes from the desktop
# or from this bridge does not (marks 2, 3).
DAY = "yos: calendar.app.act refused: nothing called Dentist on 2026-12-27; the day holds: Therapy 9:00, Bank 14:00"
seen, text = marks("calendar", "update_event", {"title": "Dentist"}, fails=True, error=DAY)
check("an app's refusal that lists the day marks", seen == ["calendar.update_event"] and "Therapy" in text, (seen, text))
for why, err in (("the desktop's grant", "yos: GRANT: not allowed for this session"),
                 ("a role's reach", "yos: REACH: the role may not"),
                 ("the surface, before any handler", "yos: calendar.app.act refused: `title` needs argument of type text"),
                 ("an app with no such action", "yos: calendar.app.act refused: this app has no action nope"),
                 ("a failure that is not a refusal", "yos: broken")):
    seen, text = marks("calendar", "update_event", {"title": "Dentist"}, fails=True, error=err)
    check("%s leaves no mark" % why, seen == [], (seen, text))
seen, text = marks("music", "pause", fails=True, error="yos: music.app.act refused: nothing is playing: Song Title")
check("a listed act's refusal leaves no mark", seen == [], seen)
seen, text = marks("browser", "click", {"ref": 9}, fails=True, error="yos: browser.app.act refused: PAGE: the control is covered by 'Accept my bank cookies'")
check("the browser's own no marks as it", seen == ["browser.click"], seen)
forget()
mcp.guard_act = lambda args, wire=None: ("the person said no", "", None, None)
text, failed = mcp.run_tool(mcp.BY_NAME["os_act"], {"app": "notes", "action": "read_notes", "args": {}})
check("a refusal of this bridge (a card said no, a mode, a grade) leaves no mark and runs nothing",
      mcp._SAW_PRIVATE == [] and DESK["calls"] == [] and "said no" in text, (mcp._SAW_PRIVATE, DESK["calls"], text))
mcp.guard_act = lambda args, wire=None: (None, "", None, None)

# 7d. A listed act's answer says that it was done, and nothing else the app says: not its summary line either (marks 2, 2).
SONG = "Paused: Song Title by Someone\naccepted: True, settled: True\nstate: {\"track\":\"Song Title\"}\n(more state: `yos describe %s`)"
for app, action, args in (("music", "pause", {}), ("music", "set_volume", {"level": 30}), ("terminal", "set_layout", {"layout": "2"}),
                          ("terminal", "set_opacity", {"value": 0.5}), ("notes", "new_note", {"title": "x"}), ("shell", "set_volume", {"level": 5})):
    seen, text = marks(app, action, args, answer=SONG)
    check("%s.%s: the answer says it was done and not what the app says" % (app, action),
          "Song Title" not in text and "Someone" not in text and "state" not in text and "accepted: True, settled: True" in text, text)
seen, text = marks("notes", "read_notes", answer=SONG)
check("an act that marks is answered as it came", "Paused: Song Title" in text and "state: " in text, text)
check("a result stays: files_list answers with its names",
      "a.txt" in marks("shell", "files_list", answer="Listed ~\naccepted: True, settled: True\n{\"names\":[\"a.txt\"]}\nstate: {}")[1])

# 7e. The everyday acts that must not begin to ask (marks 2, 4): they answer with what the mind gave.
for app, action, args in (("shell", "show_to_person", {"name": "notes"}), ("shell", "files_new_folder", {"path": "~/a"}),
                          ("shell", "files_new_file", {"path": "~/a/b.txt"}), ("shell", "files_rename", {"path": "~/a/b.txt", "new_name": "c.txt"})):
    seen, text = marks(app, action, args)
    check("%s.%s leaves no mark" % (app, action), seen == [], seen)

# 8. The list, held to the apps' own tables. An action nobody thought of marks; an entry no app has is a mistake.
framework = open(os.path.join(ROOT, "crates/yantrik-ipc-contracts/src/framework_apps.rs"), encoding="utf-8").read()
SURFACE_OF = {m.group(1): m.group(2) for m in re.finditer(r'app\("yantrik-([a-z-]+)", "([a-z-]+)"', framework)}
SURFACE_OF.update({m.group(1): m.group(2) for m in re.finditer(r'secret_app\("yantrik-([a-z-]+)", "([a-z-]+)"', framework)})
ACTION = re.compile(r'(?:Action::new|\bact)\(\s*"([a-z][a-z_-]*)"')


def declared(*folders, shell=False):
    """The action names the source under these folders declares, tests apart."""
    names = set()
    for folder in folders:
        for here, _, files in os.walk(os.path.join(ROOT, folder)):
            for name in files:
                if name.endswith(".rs") and not re.search(r"tests?\.rs$", name) and "/tests" not in here + "/":
                    text = open(os.path.join(here, name), encoding="utf-8").read()
                    names |= set(re.findall(r'Action::new\(\s*"([a-z][a-z_-]*)"', text) if shell else ACTION.findall(text))
    return names


TABLES = {surface: declared("apps/" + program) for program, surface in SURFACE_OF.items()
          if os.path.isdir(os.path.join(ROOT, "apps", program))}
TABLES["shell"] = declared("crates/yantrik-ui/src", shell=True)
TABLES["browser"] = set(re.findall(r"^    def ([a-z_]+)\(", open(os.path.join(ROOT, "apps/browser/yantrik_browser/service.py"),
                                                                      encoding="utf-8").read().split("# ── looking ──", 1)[1], re.M))
check("the tables are read: every app and the shell's and the browser's have actions",
      len(TABLES) >= 18 and all(v for k, v in TABLES.items() if k != "mind-desk") and "new_note" in TABLES["notes"] and "set_volume" in TABLES["shell"]
      and "read" in TABLES["browser"], {k: len(v) for k, v in TABLES.items()})
for surface, action in sorted(mcp.LEAVES_NO_MARK):
    check("%s.%s on the list is an action some app has" % (surface, action),
          action in TABLES.get(surface, ()), sorted(TABLES.get(surface, ()))[:5])
    why = mcp.LEAVES_NO_MARK[(surface, action)]
    check("and it says why", isinstance(why, str) and len(why.split()) >= 3, why)
check("the list is short beside the tables", len(mcp.LEAVES_NO_MARK) < sum(len(v) for v in TABLES.values()) // 6,
      (len(mcp.LEAVES_NO_MARK), sum(len(v) for v in TABLES.values())))
for surface, names in sorted(TABLES.items()):
    for action in sorted(names):
        seen, text = marks(surface, action)
        listed = (surface, action) in mcp.LEAVES_NO_MARK
        if mcp.marked_by_its_own_rule(surface, action):
            continue   # marked by a rule that names its mark: the screen, a command's output, an agent's session (the cases above)
        check("%s.%s: marked, or on the list" % (surface, action), bool(seen) != listed, (seen, listed))
        if listed:
            check("%s.%s: listed, its answer holds no state" % (surface, action),
                  "state: " not in text and "(more state: " not in text, text)

print()
if FAILED:
    print("%d failed" % len(FAILED))
    sys.exit(1)
print("all ok")
