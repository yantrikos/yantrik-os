#!/usr/bin/env python3
"""What a read leaves in the desktop's record: `read`, and now `outside` as well (#2049, web 3a).

    python3 deploy/yantrik-os/yos-mcp-selftest-outside.py

Every read of today keeps its mark in `read` and adds one in `outside`, the list of what a conversation took in from outside
(a page, a screen, a mail, a command's output, another agent's answer, a file). A page in the browser may be the person's
webmail, so it never moves from `read` to `outside` alone. The shell keeps both; the bridge sends both and reads the shell's
`outside` back for a correction. The desktop is faked at its seams (`shell_call`, `run_yos`): what is asked is the bridge's own.
"""
import importlib.util
import os
import sys
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
loader = SourceFileLoader("yosmcp_outside", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_outside", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)

FAILED = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


ANSWER = "Done.\naccepted: True, settled: True\nstate: {\"title\":\"Dentist\"}\n(more state: `yos describe %s`)"


class Desk:
    """The desktop's side: the Lens conversation's record (what `taint_mark` adds), and whether it can be written to."""

    def __init__(self):
        self.reset()

    def reset(self):
        self.read, self.outside, self.marks, self.broken = [], [], [], False
        self.sends_outside = True      # a desktop that keeps the second list

    def scope(self):
        answer = {"follows": True, "scope": "ab" * 16, "begun": "person", "kind": "lens", "read": list(self.read)}
        if self.sends_outside:
            answer["outside"] = list(self.outside)
        return answer

    def call(self, name, payload, timeout=None):
        if name == "taint_scope":
            return self.scope(), None
        if name == "taint_mark":
            self.marks.append(dict(payload))
            if self.broken:
                return None, "no answer"
            if payload.get("read") and payload["read"] not in self.read:
                self.read.append(payload["read"])
            if payload.get("outside") and payload["outside"] not in self.outside:
                self.outside.append(payload["outside"])
            return self.scope(), None
        return {}, None


DESK = Desk()


RAN = []


def run_yos(argv, timeout, **kw):
    RAN.append(list(argv))
    answer = ANSWER
    return mcp._Ran(0, answer % (argv[2] if len(argv) > 2 else "app") if "%s" in answer else answer, "")


def forget():
    """A conversation that has read nothing, on a desktop that is working."""
    del mcp._SAW_PRIVATE[:]
    del mcp._UNMARKED[:]
    for name in ("_OUTSIDE", "_OUTSIDE_LOST"):
        if hasattr(mcp, name):
            del getattr(mcp, name)[:]
    mcp._SCOPE.update({"id": None, "kind": None})
    mcp._LEFT.clear()
    mcp._LENS["follows"] = None
    DESK.reset()


mcp.run_yos = run_yos
mcp.guard_act = lambda args, wire=None: (None, "", None, None)
mcp.shell_state = lambda: {}
mcp.shell_call = DESK.call
mcp.TAINT_OFF = False
mcp._TOKENLESS_ACT_FOR_TESTS = True


def act(app, action, args=None):
    text, failed = mcp.run_tool(mcp.BY_NAME["os_act"], {"app": app, "action": action, "args": args or {}})
    return text


def correction_asks():
    return bool(mcp.correction_tainted("calendar", "update_own_event"))


def every_read_is_in_both_lists(name, read, expect_read):
    forget()
    read()
    sent = [m for m in DESK.marks if m.get("read") == expect_read]
    check("%s: the shell is told `read`" % name, bool(sent), DESK.marks)
    check("%s: and `outside`, the same name" % name, bool(sent) and sent[0].get("outside") == expect_read, DESK.marks)
    check("%s: the shell's record holds both" % name, expect_read in DESK.read and expect_read in DESK.outside, (DESK.read, DESK.outside))
    check("%s: a correction afterwards is a card" % name, correction_asks())


# 1. Every read of today, by the way it is made.
every_read_is_in_both_lists("a screen read", lambda: act("shell", "read_screen"), "shell.read_screen")
every_read_is_in_both_lists("a file from Downloads", lambda: act("shell", "files_look", {"path": "~/Downloads/a.txt"}), "shell.files_look")
every_read_is_in_both_lists("a mail", lambda: act("email", "search", {"query": "x"}), "email.search")
every_read_is_in_both_lists("a note", lambda: act("notes", "read_notes"), "notes.read_notes")
every_read_is_in_both_lists("a page in the browser", lambda: mcp.run_browser_tool(mcp.BY_NAME["web_read"], {"words": "x", "url": "https://example.com/"}), "browser.read")
every_read_is_in_both_lists("another agent's session", lambda: mcp.call_tool(mcp.AGENT_BY_NAME["read_agent"], {"agent": "pi:c-1"}), "read_agent")
every_read_is_in_both_lists("a hand-off that waited", lambda: mcp.call_tool(mcp.AGENT_BY_NAME["hand_off"], {"role": "reviewer", "task": "t", "wait_seconds": 5}), "hand_off")
every_read_is_in_both_lists("a command's output", lambda: mcp.saw_private("a command's output"), "a command's output")

# 2. A page in the browser may be the person's webmail: it is in `read`, never in `outside` alone.
forget()
mcp.run_browser_tool(mcp.BY_NAME["web_read"], {"words": "x", "url": "https://mail.example.com/"})
check("a page is marked `read` as before", any(m.startswith("browser.") for m in DESK.read), DESK.read)
check("and never `outside` alone", all(m.get("read") for m in DESK.marks), DESK.marks)
check("a command after webmail in the browser asks, as always", mcp.read_something())

# 3. The calendar's own marks are what an own correction forgives; they are not outside text.
forget()
act("calendar", "add_event", {"title": "x"})
check("a make of the calendar's own adds no `outside`", DESK.outside == [] and not correction_asks(), (DESK.outside, DESK.marks))
forget()
act("calendar", "update_own_event", {"id": "1"})
check("nor does its own correction", DESK.outside == [] and not correction_asks(), (DESK.outside, DESK.marks))

# 4. A mark that cannot be written: the conversation counts as having read outside text, the calendar's own included.
forget()
DESK.broken = True
act("calendar", "add_event", {"title": "x"})
check("an own make whose mark was not written: a correction is a card", correction_asks())
forget()
DESK.broken = True
act("notes", "read_notes")
check("a note whose mark was not written: a correction is a card", correction_asks())

# 5. The shell's word. Outside text it holds that this bridge never marked (a page read by its own `web_fetch`) asks a
# correction, and asks nothing of a command: that is what `read` is for.
forget()
DESK.outside.append("web_fetch")
check("outside text the shell holds: a correction is a card", correction_asks())
check("and no private read is held for it", not mcp.read_something() and mcp._SAW_PRIVATE == [], mcp._SAW_PRIVATE)
forget()
check("a conversation that read nothing: a correction goes ahead", not correction_asks())

# 6. A desktop that keeps no `outside` yet leaves the rule as it was: a read other than the calendar's still asks.
forget()
DESK.sends_outside = False
act("notes", "read_notes")
check("a desktop without the list: a read still asks a correction", correction_asks())

# 7. A hand-over carries both marks to the receiver before its first word (the shell says so in `taint_scope`).
forget()
HANDED = {"follows": False, "said": "its own", "conversation_allowed": False,
          "inherited": {"read": ["os_describe"], "outside": ["os_describe", "web_fetch"]}}
mcp.shell_call = lambda name, payload, timeout=None: (HANDED, None) if name == "taint_scope" else ({}, None)
mcp.sync_scope()
check("the receiver holds what the sender read", "os_describe" in mcp._SAW_PRIVATE and mcp.read_something(), mcp._SAW_PRIVATE)
check("and what the sender took in from outside", correction_asks())
mcp.shell_call = DESK.call

# 8. A mark that could not be written is known to the bridge alone: a hand-over made meanwhile carries `outside` all the same,
# because the bridge tells the desktop in the call that hands over, before the hand-over leaves.
def handed_over():
    return [a for a in RAN if "new_agent" in a]


forget()
DESK.broken = True
act("notes", "read_notes")
DESK.broken = False
del RAN[:], DESK.marks[:]
act("shell", "new_agent", {"mind": "pi", "task": "t"})
check("a hand-over after a lost mark: it went", len(handed_over()) == 1, RAN)
check("and the desktop was told `outside` first", "notes.read_notes" in DESK.outside, (DESK.outside, DESK.marks))
forget()
DESK.broken = True
act("notes", "read_notes")
del RAN[:]
text = act("shell", "new_agent", {"mind": "pi", "task": "t"})
check("a desktop that cannot be told yet: the hand-over goes as it always did, not held up", len(handed_over()) == 1 and "REFUSED" not in text, (RAN, text))
forget()
DESK.broken = True
act("notes", "read_notes")
del RAN[:]
act("shell", "stop_agent", {"agent": "pi:c-1"})
check("a call that hands nothing over is not held up", any("stop_agent" in a for a in RAN), RAN)
forget()
del RAN[:]
act("shell", "new_agent", {"mind": "pi", "task": "t"})
check("a hand-over with nothing lost asks nothing more", len(handed_over()) == 1 and DESK.marks == [], (RAN, DESK.marks))

if FAILED:
    print("\n%d failed" % len(FAILED))
    sys.exit(1)
print("\nall passed")
