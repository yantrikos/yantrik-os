#!/usr/bin/env python3
"""A tainted conversation: what asks in Auto, and nothing in Bypass (#1519, #1522, #1687).

    python3 deploy/yantrik-os/yos-mcp-selftest-conversation.py

Hermes reaches the desktop through one bridge, and its first `os_describe` tainted every later
command (24 cards in one session, #1519). The private-read flag is per conversation (the shell names
it: `crates/yantrik-ui/src/conversation_allow.rs`). The one-answer-per-conversation card of #1521 is
retired: it was only ever offered in the old plain Bypass, which is Auto now, and Bypass asks nothing,
a tainted session included. What is left to prove here is that Bypass raises no card and records
everything, that Auto still asks for a tainted outward call, and how the taint scope follows the
person's chat (Findings A and E of #1522). The desktop is faked at the seams the bridge reads
(`shell_call`, the card, the app's description); the decision, the taint and the argv are the bridge's own.
"""
import importlib.util
import os
import sys
import threading
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
loader = SourceFileLoader("yosmcp_conversation", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_conversation", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)

FAILED = []
RUN = "Run a command. What it runs can do anything you can."


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


class FakeShell:
    """The desktop's side: which conversation a call is in, what it read, and what was answered."""

    def __init__(self, mode):
        self.mode = mode
        self.here = threading.local()      # the conversation of the call being made
        self.reads = {}                     # conversation -> private reads
        self.cards = []                     # (conversation, app, action) for every card raised
        self.version = {}

    def talk(self, conversation):
        self.here.key = conversation
        self.reads.setdefault(conversation, [])
        return self

    def new_chat(self, old, new):
        """The person's +: a conversation that has read nothing."""
        self.reads[new] = []

    def call(self, name, payload, timeout=None):
        key = self.here.key
        if name == "taint_scope":
            return self.scope(key), None
        if name == "taint_mark":
            self.reads[key].append(payload.get("read", ""))
            return self.scope(key), None
        if name == "request_approval":
            return {"status": "not_needed", "mode": self.mode}, None
        return {}, None

    def scope(self, key):
        return {"follows": True, "scope": ("%032x" % abs(hash(key)))[:32], "begun": "person",
                "kind": "turn" if "@turn-" in key else "lens",
                "read": list(self.reads[key])}

    def ask(self, app, action, grade, purpose, bound, requester, must_ask=False):
        """The card."""
        key = self.here.key
        self.cards.append((key, app, action))
        return True, "", "grant-%d" % len(self.cards)


def drive(shell, app, action, args=None, purpose=RUN, cannot_undo=False):
    """guard_act as the bridge runs it, on this fake desktop. Returns (refusal, audit, grant)."""
    saved = {k: getattr(mcp, k) for k in ("shell_state", "mind_mode", "machine_ceiling", "standing_rules",
             "action_detail", "ask_the_person", "shell_call", "TAINT_OFF")}
    mcp.shell_state = lambda: {}
    mcp.mind_mode = lambda state: (shell.mode, [])
    mcp.machine_ceiling = lambda state: "dangerous"
    mcp.standing_rules = lambda state: []
    mcp.action_detail = lambda a, b: ("standard", purpose + (" It is not recoverable." if cannot_undo else ""))
    mcp.ask_the_person = shell.ask
    mcp.shell_call = shell.call
    mcp.TAINT_OFF = False
    try:
        refusal, _note, audit, grant = mcp.guard_act({"app": app, "action": action, "args": dict(args or {"command": "ls"})})
    finally:
        for k, v in saved.items():
            setattr(mcp, k, v)
    return refusal, audit, grant


def fresh_bridge():
    """A bridge that has read nothing, as a new process."""
    with mcp._SCOPE_LOCK:
        mcp._SAW_PRIVATE[:] = []
        mcp._UNMARKED[:] = []
        mcp._LEFT.clear()
        mcp._SCOPE["id"] = None
        mcp._SCOPE["kind"] = None
        mcp._LENS["follows"] = None
    mcp._VISITED.clear()


def read_private(shell):
    """os_describe of Notes: a private read, marked to the caller's conversation."""
    saved = mcp.shell_call, mcp.TAINT_OFF
    mcp.shell_call, mcp.TAINT_OFF = shell.call, False
    try:
        mcp.saw_private("os_describe")
    finally:
        mcp.shell_call, mcp.TAINT_OFF = saved


# ── The story from the VM: Hermes in Bypass, after reading Notes ───────────────────────────────
fresh_bridge()
sh = FakeShell("bypass_all").talk("hermes:gateway@turn-1-1")
read_private(sh)
for n in (1, 2, 3):
    refusal, audit, grant = drive(sh, "terminal", "run", {"command": "echo %d" % n})
    check("command %d, after os_describe, in Bypass raises no card" % n, len(sh.cards) == 0 and grant is None and refusal is None, sh.cards)
    check("command %d is audited, in full" % n, bool(audit) and audit["mode"] == "bypass_all" and audit["args_json"] == {"command": "echo %d" % n}, audit)

# ── Bypass asks nothing, whatever the call is (#1687) ─────────────────────────────────────────
for label, app, action, args, purpose, undo in (
        ("a hand-off", "shell", "new_agent", {"mind": "pi", "task": "x"}, "Start an agent.", False),
        ("sending text to an agent", "shell", "send_to_agent", {"agent": "pi:c1", "text": "x"}, "Send text to an agent.", False),
        ("what the app says cannot be undone", "terminal", "run", {"command": "rm -rf /tmp/x"}, RUN, True)):
    before = len(sh.cards)
    refusal, audit, grant = drive(sh, app, action, args, purpose=purpose, cannot_undo=undo)
    check("Bypass: %s raises no card, runs and is recorded" % label,
          len(sh.cards) == before and refusal is None and grant is None and bool(audit) and audit["mode"] == "bypass_all", (sh.cards[before:], refusal, audit))
for label, call in (("a new web address", ("standard", "browser", "go", False, "bypass_all", [], "dangerous")),):
    verdict, detail = mcp.decide(*call, tainted=True)
    check("Bypass: %s is a run, written down (decide)" % label, (verdict, detail) == ("run", True), (verdict, detail))
verdict, detail = mcp.decide("standard", "shell", "agent_run", False, "bypass_all", [], "dangerous", tainted=True, declared=True)
check("Bypass: an always-asked action is a run, written down (decide)", (verdict, detail) == ("run", True), (verdict, detail))

# ── Auto still asks for a tainted outward call ────────────────────────────────────────────────
for mode in ("ask", "auto"):
    fresh_bridge()
    sh = FakeShell(mode).talk("hermes:gateway@turn-2-1")
    read_private(sh)
    refusal, audit, grant = drive(sh, "terminal", "run")
    check("%s: a tainted command asks" % mode, len(sh.cards) == 1 and grant, (sh.cards, refusal))
    before = len(sh.cards)
    drive(sh, "shell", "new_agent", {"mind": "pi", "task": "x"}, purpose="Start an agent.")
    check("%s: a tainted hand-off asks" % mode, len(sh.cards) == before + 1, sh.cards)
fresh_bridge()
sh = FakeShell("plan").talk("hermes:gateway@turn-2-2")
read_private(sh)
refusal, audit, grant = drive(sh, "terminal", "run")
check("plan: a tainted command is refused, with no card", refusal and not sh.cards, (sh.cards, refusal))

# ── A new chat starts clean; two conversations on one bridge read separately ──────────────────
fresh_bridge()
sh = FakeShell("auto").talk("pi:main@a")
read_private(sh)
check("pi, in the Lens chat, has read something", mcp._SAW_PRIVATE == ["os_describe"], mcp._SAW_PRIVATE)
sh.new_chat("pi:main@a", "pi:main@b")
sh.talk("pi:main@b")
fresh_bridge()
check("a new chat has read nothing", mcp._SAW_PRIVATE == [], mcp._SAW_PRIVATE)

# ── Finding A (#1522): moving between the Lens conversation and a turn of its own is not a + ──
fresh_bridge()
sh = FakeShell("auto").talk("hermes:main@lens1")
read_private(sh)
check("the Lens conversation read something", mcp._SAW_PRIVATE == ["os_describe"], mcp._SAW_PRIVATE)
lens_id = mcp._SCOPE["id"]
sh.talk("hermes:gateway@turn-5-1")
mcp.sync_scope.__globals__["shell_call"], _was = sh.call, mcp.shell_call
try:
    mcp.sync_scope()
    check("a turn that is not the Lens's starts with nothing read", mcp._SAW_PRIVATE == [], mcp._SAW_PRIVATE)
    check("the Lens scope is not left for good", lens_id not in mcp._LEFT, mcp._LEFT)
    sh.talk("hermes:main@lens1")
    mcp.sync_scope()
    check("back in the Lens conversation, what it read is read again", mcp._SAW_PRIVATE == ["os_describe"], mcp._SAW_PRIVATE)
    check("and the bridge follows the Lens scope again", mcp._SCOPE["id"] == lens_id, mcp._SCOPE)
    sh.talk("hermes:main@lens2")
    mcp.sync_scope()
    check("the person's + (Lens to Lens) still clears", mcp._SAW_PRIVATE == [] and lens_id in mcp._LEFT, (mcp._SAW_PRIVATE, mcp._LEFT))
finally:
    mcp.shell_call = _was

# ── Finding E (#1522): a turn's reads join the Lens scope on the way back ─────────────────────
fresh_bridge()
sh = FakeShell("auto").talk("hermes:gateway@turn-7-1")
read_private(sh)
check("a phone turn read something", mcp._SAW_PRIVATE == ["os_describe"], mcp._SAW_PRIVATE)
sh.talk("hermes:main@lens9")
sh.reads["hermes:main@lens9"] = []
mcp.sync_scope.__globals__["shell_call"], _was = sh.call, mcp.shell_call
try:
    mcp.sync_scope()
    check("in the next Lens turn the phone turn's read is still held", mcp._SAW_PRIVATE == ["os_describe"], mcp._SAW_PRIVATE)
    check("and the shell's Lens scope now holds it", sh.reads["hermes:main@lens9"] == ["os_describe"], sh.reads)
    before = len(sh.cards)
    drive(sh, "shell", "new_agent", {"mind": "pi", "task": "x"}, purpose="Start an agent.")
    check("a hand-off asks in that Lens turn", len(sh.cards) == before + 1, sh.cards)
finally:
    mcp.shell_call = _was

sys.exit(1 if FAILED else 0)
