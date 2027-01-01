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
    del mcp._OUTSIDE[:]
    del mcp._OUTSIDE_LOST[:]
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
                          ("shell", "show_web_page", {"url": "https://example.org/"}),
                          ("shell", "files_new_file", {"path": "~/a/b.txt"}), ("shell", "files_rename", {"path": "~/a/b.txt", "new_name": "c.txt"})):
    seen, text = marks(app, action, args)
    check("%s.%s leaves no mark" % (app, action), seen == [], seen)

# 7f. The acts that name a window hand over its title (marks 3, 2): they mark.
for action, args in (("close_window", {"title": "Inbox"}), ("focus_window", {"title": "Inbox"}), ("minimise_window", {"title": "Inbox"}),
                     ("maximise_window", {"title": "Inbox"}), ("show_desktop", {})):
    seen, text = marks("shell", action, args)
    check("shell.%s marks: its answer holds the titles of windows" % action, seen == ["shell.%s" % action], seen)
check("and none of them is on the list", not any(a in ("close_window", "focus_window", "minimise_window", "maximise_window", "show_desktop")
                                                for s_, a in mcp.LEAVES_NO_MARK))

# 7g. An app's words must not stop its refusal from marking, nor a refusal that is the desktop's own from passing (marks 3, 4).
# The markers count only at the start of the refusal, after the `yos:` prefix.
for title in ("REACH: 5k run", "GRANT: nothing", "no socket for 'x'"):
    day = "yos: calendar.app.act refused: nothing called Dentist on 2026-12-27; the day holds: %s 9:00, Bank 14:00" % title
    seen, text = marks("calendar", "update_event", {"title": "Dentist"}, fails=True, error=day)
    check("an event titled %r in the day's list: the refusal marks and the day is the answer" % title,
          seen == ["calendar.update_event"] and title in text and "is not running" not in text, (seen, text))
for why, err in (("REACH", "yos: REACH: shell.agent_run is outside the Reviewer's reach"), ("GRANT", "yos: GRANT: the grant did not hold"),
                 ("no socket", "yos: no socket for 'calendar' (try: yos ls)"),
                 ("REACH, as the app's dispatch words it", "yos: calendar.app.act refused: REACH: calendar.add_event is outside the Reviewer's reach"),
                 ("GRANT, as the app's dispatch words it", "yos: calendar.app.act refused: GRANT: the grant did not hold")):
    seen, text = marks("calendar", "list_events", fails=True, error=err)
    check("a refusal that begins %s still leaves no mark" % why, seen == [], (seen, text))
    check("and still says what it said", ("REACH" in why and "REACH" in text) or ("GRANT" in why and "GRANT" in text) or "not running" in text, text)

# Turned away by the desktop before any handler: from the person's phone, or while the screen is locked (#2211). Nothing was read.
PHONE = "PHONE: email.open_message was asked from the person's phone, where a mind may only read. Nothing was run and nobody was asked."
LOCK = "LOCKED: the desktop is waiting for the person to sign in"
for why, app, err in (("the phone", "email", "yos: email.app.act refused: " + PHONE), ("the lock", "shell", "yos: shell.app.act refused: " + LOCK)):
    seen, text = marks(app, "open_message", fails=True, error=err)
    check("a refusal for %s leaves no mark and says why" % why, seen == [] and text.startswith("REFUSED \u2014 nothing was run.") and err[-40:] in text, (seen, text))
for words in (PHONE + " The day holds: Therapy 9:00", LOCK + ": Therapy 9:00", "PHONE: call the clinic 9:00"):
    seen, text = marks("calendar", "update_event", {"title": "Dentist"}, fails=True, error="yos: calendar.app.act refused: " + words)
    check("an app's words that begin like it mark", seen == ["calendar.update_event"], (seen, text))

# 7h. Every act on the list answers with what it was done and nothing of another thing. SHAPES gives each the result its app
# really answers with, read from the source named beside it, and a word of another thing is put in every field the app fills
# from outside the call: a summary line, the state, a title, a path, a notice. None may reach the mind (marks 3, 5).
OTHER = "Zebrafish"
LEVEL = {"available": True, "level": 30}
VALUE = {"set": 30}
PANEL = {"raised": True}
FOLDER = {"path": "/home/p/Documents", "entries": 3, "free_space": "5.5 GB free", "loading": False, "operation_busy": False, "notice": "", "view": "list"}
SHAPES = {
    # apps/notes/src/describe.rs `written`, answered by `Expect::Made`: the note the mind gave, and the window's notice.
    ("notes", "new_note"): {"filename": "groceries.md", "title": "Groceries", "path": "/home/p/Notes/groceries.md", "lines": 1,
                            "saved": True, "notice": "Moved %s to the Trash" % OTHER},
    # apps/music-player/src/answers.rs `report`: mpv's report, with the file the player is on.
    ("music", "pause"): {"playing": False, "paused": True, "path": "/home/p/Music/%s.mp3" % OTHER, "position": 1.5, "reported_by": "mpv"},
    ("music", "set_volume"): {"playing": True, "paused": False, "path": "/home/p/Music/%s.mp3" % OTHER, "volume": 30, "reported_by": "mpv"},
    # apps/terminal/src/update/panes.rs `body`, and the see-through answer of tests/see_through.rs.
    ("terminal", "set_opacity"): {"percent": 70},
    ("terminal", "set_layout"): {"tab": 0, "panes": 2, "starting": 0, "layout": "split", "focus": 0, "zoomed": False,
                                 "type_in_all_panes": False, "notice": "cd /home/p/%s" % OTHER},
    # crates/yantrik-ui/src/control.rs (`open_app`) with app_glance::shape: the app's summary line and each action.
    ("shell", "open_app"): {"launching": "email", "describe_as": "email", "window": "appeared", "where": "on the desktop", "shown": True,
                            "app": {"state": "Mail: %s from Dr. Rao" % OTHER, "actions": ["open_message {id}", "search {query}"]}},
    ("shell", "show_app"): {"showing": "email"},                                # control.rs `show_app`
    # control_world_time.rs `answer`: four facts of the clock.
    ("shell", "time_in"): {"there": "Sat 2 Jan 2027, 02:16 (UTC+11:00)", "here": "Fri 1 Jan 2027, 15:16 (UTC+00:00)",
                           "zone": "Australia/Sydney", "difference": "11 h ahead of here"},
    ("shell", "lock"): {"locked": True},                                        # control.rs `lock`
    # setting_places.rs `show_where` and `place`: the index's own words, never the page's.
    ("shell", "show_where"): {"status": "matched", "place": {"id": "shell.set_wallpaper", "words": ["wallpaper"], "page": "Appearance",
                                                             "help": "Choose a wallpaper, or Custom for your own.", "visible": False}},
    # control_files.rs `where_now`: the folder on screen and names, never a file's text.
    ("shell", "files_list"): FOLDER,
    ("shell", "files_find"): FOLDER,
    **{("shell", n): FOLDER for n in ("files_new_folder", "files_new_file", "files_rename")},
    ("shell", "show_to_person"): {"shown": "notes", "answer": "Notes is in front of the person."},   # the shell's receipt
    ("shell", "show_web_page"): {"opened": True},  # control_ask_window_link::off_the_ui_thread
    **{("shell", n): LEVEL for n in ("set_volume", "set_mute", "set_brightness")},          # control_levels_actions.rs
    **{("shell", n): {"mic_muted": True} for n in ("set_mic_mute", "mute_mic")},
    ("shell", "set_theme"): {"theme": "lake"}, ("shell", "set_dark_style"): {"dark": True, "changed": True},   # control_theme.rs
    ("shell", "set_do_not_disturb"): {"do_not_disturb": True}, ("shell", "set_auto_lock"): {"auto_lock": 300},   # control.rs
    ("shell", "set_power_profile"): {"power_profile": "balanced"},
    **{("shell", n): PANEL for n in ("open_quick_settings", "open_power_menu", "open_cheat_sheet")},   # the panel's `raised`
    **{("shell", n): {"closed": True} for n in ("close_quick_settings", "close_power_menu", "close_cheat_sheet", "close_today", "close_clipboard")},
    # crates/yantrik-ui/src/approval_answer.rs: the request's id and its status, the grant it authorises.
    **{("shell", n): {"request_id": "r1", "status": "pressed"} for n in ("approvals_test_state", "request_approval", "approval_status")},
    ("shell", "consume_approval"): {"request_id": "r1", "consumed": True, "authorises": "notes.new_note"},
    **{("shell", n): {"mode": "ask"} for n in ("set_mind_mode", "record_unasked_action", "close_mind_menu")},
    ("shell", "show_mind_audit"): {"showing": "the record of unasked actions", "entries": 4, "note": "it is on the person's screen now"},
    **{("shell", n): {"agent": "pi:1"} for n in ("new_agent", "send_to_agent", "stop_agent", "show_agent")},   # control_agents.rs: the agent's id
}
for key in sorted(mcp.LEAVES_NO_MARK):
    check("%s.%s on the list has an answer in the shape its app gives" % key, key in SHAPES, "add it to SHAPES, with the source")
for key, result in sorted(SHAPES.items()):
    if key not in mcp.LEAVES_NO_MARK:
        continue
    answer = ("%s said something about %s.\naccepted: True, settled: True\n%s\nstate: {\"title\":\"%s\"}\n(more state: `yos describe %s`)"
              % (key[1], OTHER, json.dumps(result, indent=2), OTHER, key[0]))
    seen, text = marks(key[0], key[1], answer=answer)
    check("%s.%s: nothing of another thing reaches the mind" % key, OTHER not in text and "accepted: True, settled: True" in text, text)
    check("%s.%s: and what it did is still said" % key, all(json.dumps(v) in text for k, v in result.items()
          if k not in ("notice", "path", "app") and not isinstance(v, (dict, list)) and v is not None), text)
shape_text = marks("shell", "open_app", answer="x\naccepted: True, settled: True\n%s\nstate: {}" % json.dumps(SHAPES[("shell", "open_app")], indent=2))[1]
check("open_app keeps `app.actions`, which is how to drive the app, and drops `app.state`",
      "open_message {id}" in shape_text and "search {query}" in shape_text and "state" not in shape_text and "describe_as" in shape_text, shape_text)
check("a result that cannot be read is answered by the shell's line alone",
      OTHER not in marks("music", "pause", answer="%s\naccepted: True, settled: True\n{ not json %s" % (OTHER, OTHER))[1])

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
