#!/usr/bin/env python3
"""The bridge never quiets an own correction by itself; it goes ahead only on the shell's word (#2031).

    python3 deploy/yantrik-os/yos-mcp-selftest-own.py

`calendar.update_own_event` is a `change`, so `guard_act` asks. What makes it a correction that needs no card (made by this
agent in this chat, untouched since, inside the app, a turn the person opened, nothing tainted) is the shell's and the app's
to establish, so the bridge asks the shell and runs the call only on its `not_needed`. The fake shell here answers
`not_needed` exactly when `own-vectors.json` says `run`, and a card otherwise; the bridge must follow it in every mode, run a
shell that cannot answer as a card, and leave everything off the list asking as before.
"""
import importlib.util
import json
import os
import sys
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
loader = SourceFileLoader("yosmcp_own", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_own", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)

FAILED = []
VECTORS = json.load(open(os.path.join(HERE, "own-vectors.json")))["vectors"]


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


PAYLOADS = []
# What the shell says when the app's own facts rule a correction out before any card (`make_list::refused_before_card`).
REFUSED = ("OWN: calendar.update_own_event changes only what this agent made in this chat, that nobody has changed since, and that stays inside "
           "this calendar; ev-1 is not that, so it was not changed and no card was raised. `update_event` with the same arguments "
           '{"id":"ev-1"} changes any event, and raises a card the person answers')
UNREAD = [False]  # what the stand-in for `sync_scope` says the desktop could not read


def run(mode, app, action, shell_says, marks=()):
    """guard_act in `mode`, the shell answering the card request with `shell_says` (a status, or None for no answer).
    Returns the refusal, the note that came back, and the requests the shell was sent."""
    sent = []
    del PAYLOADS[:]

    def shell_call(name, payload, timeout=None):
        sent.append(name)
        PAYLOADS.append((name, payload))
        if shell_says == "refused":
            return None, "yos: shell.app.act refused: " + REFUSED   # as the real `yos` prints it (its `request`)
        if shell_says is None:
            return None, "the desktop did not answer"
        if shell_says == "not_needed":
            return {"status": "not_needed", "mode": mode}, None
        return {"request_id": "r-1"}, None

    def detail(app_, action_):
        mcp._LOCAL.take_backs = {"take_back_correction"}
        mcp._LOCAL.kinds = {action_: "change"}
        return "standard", "Move or rename an event this caller created itself."

    saved = {k: getattr(mcp, k) for k in ("shell_state", "mind_mode", "machine_ceiling", "standing_rules", "action_detail",
                                          "carries_private", "shell_call", "approval_decision")} if hasattr(mcp, "approval_decision") else \
            {k: getattr(mcp, k) for k in ("shell_state", "mind_mode", "machine_ceiling", "standing_rules", "action_detail", "carries_private", "shell_call")}
    mcp.shell_state = lambda: {"mind_mode": {"make_list": [], "kinds_not_declared": []}}
    mcp.mind_mode = lambda s: (mode, [])
    mcp.machine_ceiling = lambda s: "dangerous"
    mcp.standing_rules = lambda s: []
    mcp.action_detail = detail
    mcp.carries_private = lambda *a, **k: ""
    mcp.shell_call = shell_call
    # What this conversation has read, as the bridge holds it; the desktop is not asked for more.
    held, unread, saved_sync, mcp.sync_scope = list(mcp._SAW_PRIVATE), getattr(mcp._CALL, "unread", False), mcp.sync_scope, (lambda: setattr(mcp._CALL, "unread", UNREAD[0]))
    mcp._SAW_PRIVATE[:] = list(marks)
    # A card the person is shown is never answered here: the wait for an answer is cut short, so "ask" is what was put up.
    asked = []
    original_ask = mcp.ask_the_person

    def ask(app_, action_, grade, purpose_, bound, requester, must_ask=False):
        asked.append((app_, action_))
        return original_ask(app_, action_, grade, purpose_, bound, requester, must_ask) if shell_says in ("not_needed", None, "refused") else (False, "card raised", None)

    mcp.ask_the_person = ask
    try:
        refusal, note, _, _ = mcp.guard_act({"app": app, "action": action, "args": {"id": "ev-1"}})
    finally:
        mcp.ask_the_person = original_ask
        mcp._SAW_PRIVATE[:] = held
        mcp._CALL.unread = unread
        mcp.sync_scope = saved_sync
        for k, v in saved.items():
            setattr(mcp, k, v)
    return refusal, note, asked, sent


for v in VECTORS:
    shell = "not_needed" if v["expect"] == "run" else "card"
    refusal, note, asked, sent = run("ask", v["app"], v["action"], shell)
    ok = (refusal is None and bool(sent)) if v["expect"] == "run" else refusal is not None
    check("%s/ask: the bridge follows the shell" % v["id"], ok, (refusal, note, asked, sent))
    # Auto runs a `standard` change as it always has (only `dangerous`, what cannot be undone and what runs anything ask there):
    # a correction changes nothing in it, and the ones the rule would have asked about are written down as unasked, as before.
    refusal, note, asked, sent = run("auto", v["app"], v["action"], shell)
    check("%s/auto: as it was" % v["id"], refusal is None and not asked, (refusal, note, asked))
    # The bridge never decides it alone: a shell that cannot answer is a card, whatever the facts.
    refusal, note, asked, sent = run("ask", v["app"], v["action"], None)
    check("%s: a shell that cannot answer is not a yes" % v["id"], refusal is not None, (refusal, note))
    # Plan refuses; a bypass asks nothing, as for every change.
    refusal, note, asked, sent = run("plan", v["app"], v["action"], "not_needed")
    check("%s: plan refuses" % v["id"], refusal is not None and not asked, (refusal, asked))
    refusal, note, asked, sent = run("bypass_all", v["app"], v["action"], "not_needed")
    check("%s: a bypass is as it was" % v["id"], refusal is None, (refusal, note))

# The words of a correction that ran say what it was; nothing else gets them.
refusal, note, _, _ = run("ask", "calendar", "update_own_event", "not_needed")
check("a correction that ran is reported as the shell's own", refusal is None and note and "Take back" in note, (refusal, note))
refusal, note, _, _ = run("ask", "calendar", "update_event", "not_needed")
check("update_event is not a correction: its note is the old one", refusal is None and (not note or "Take back" not in note), (refusal, note))

# #2031, 2: what the bridge tells the shell of the taint, for a correction. The marks the same app left
# do not count; any other mark does, and so does a conversation the desktop could not read. Nothing else is told differently.
def told_tainted(marks, app="calendar", action="update_own_event", unread=False):
    UNREAD[0] = unread
    try:
        run("ask", app, action, "not_needed", marks)
    finally:
        UNREAD[0] = False
    requests = [p for n, p in PAYLOADS if n == "request_approval"]
    return bool(requests) and requests[0].get("tainted") is True


for row in json.load(open(os.path.join(HERE, "own-vectors.json")))["marks"]:
    check("%r: %s" % (row["read"], "a card" if row["counts"] else "no taint"), told_tainted(row["read"]) is row["counts"])
check("a conversation the desktop could not read is a taint", told_tainted([], unread=True))
check("the exact marks are the list's", list(mcp.OWN_MARKS) == ["calendar.add_event", "calendar.update_own_event"], mcp.OWN_MARKS)
check("an action off the list is told as it was", not told_tainted(["os_describe"], "calendar", "update_event"))

# The refusal before a card reaches the mind as the shell wrote it, with nothing before or after it that says the opposite ("above
# this session's ceiling", "let them decide"). Where the bridge asks nothing (Auto), the app's own refusal says the same.
refusal, note, asked, sent = run("ask", "calendar", "update_own_event", "refused")
check("the refusal before a card is the shell's sentence, whole", refusal == REFUSED, refusal)

# #2031, round three, 4: what a make and a correction answer is the action's own result. The line of the app's small state fields
# (`yos act` prints it after the result) can hold titles and notes of other events, and these two are the ones whose reading does
# not count; every other action is answered as before.
ANSWER = "Moved from 15:00 to 16:30\naccepted: True, settled: True\n{\"id\": \"ev-1\"}\nstate: {\"events\":[\"Therapy, 9:00\"]}\n(more state: `yos describe calendar`)"
check("the state line is left out of a correction's answer", "state:" not in mcp.answer_of("calendar", "update_own_event", ANSWER) and "Therapy" not in mcp.answer_of("calendar", "update_own_event", ANSWER))
check("and the result stays", mcp.answer_of("calendar", "update_own_event", ANSWER).startswith("Moved from 15:00 to 16:30\naccepted") and '{"id": "ev-1"}' in mcp.answer_of("calendar", "add_event", ANSWER))
check("a make's answer too", "state:" not in mcp.answer_of("calendar", "add_event", ANSWER) and "more state" not in mcp.answer_of("calendar", "add_event", ANSWER))
# Only the person's receipt can use the private take-back. A model gets the whole public call.
for on in ["2027-01-12 16:00", "2027-01-12"]:
    added = {"added": "Dentist", "id": "ev-1", "on": on, "all_day": " " not in on,
             "take_back": {"action": "take_back_event", "args": {"id": "ev-1", "key": "receipt-only"}}}
    answer = mcp.answer_of("calendar", "add_event", ANSWER.replace('{"id": "ev-1"}', mcp.json.dumps(added, indent=2)))
    check("no private receipt or state reaches the model", not any(x in answer for x in ("take_back_event", "receipt-only", "Therapy")))
    args = {"id": "ev-1", "title": "Dentist", "date": "2027-01-12"}
    if not added["all_day"]:
        args["time"] = "16:00"
    result = mcp.json.loads(answer[answer.index("{"):])
    check("the public call names the entry and its time", result.get("to_remove_it") == {"app":"calendar", "action":"delete_own_event", "args":args}, result)
for app, action in [("calendar", "update_event"), ("calendar", "list_events"), ("notes", "add_event"), ("notes", "read_notes")]:
    check("%s.%s is answered as before" % (app, action), mcp.answer_of(app, action, ANSWER) == ANSWER)

if FAILED:
    print("\n%d failed" % len(FAILED))
    sys.exit(1)
print("\nall passed")
