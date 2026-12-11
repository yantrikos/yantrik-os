#!/usr/bin/env python3
"""A tainted command is asked once per conversation in plain Bypass (#1521).

    python3 deploy/yantrik-os/yos-mcp-selftest-conversation.py

Hermes reaches the desktop through one bridge, and its first `os_describe` tainted every later
command: 24 cards in one session (#1519). The rule now: the private-read flag is per conversation
(the shell names it: `crates/yantrik-ui/src/conversation_allow.rs`), and in plain `bypass` the
person's one "Allow for the rest of this conversation" lets that conversation's tainted COMMANDS
run, each audited. The desktop is faked at the seams the bridge reads (`shell_call`, the card, the
app's description); the decision, the taint and the argv are the bridge's own. The fake shell keeps
the same rules the Rust side does: a conversation per key, an answer only in plain bypass, a new
chat is a new key with nothing read.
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
        self.answered = set()               # conversations answered "the rest of it"
        self.cards = []                     # (conversation, app, action) for every card raised
        self.press = True                   # whether the person answers the card "the rest of it"
        self.version = {}

    def talk(self, conversation):
        self.here.key = conversation
        self.reads.setdefault(conversation, [])
        return self

    def new_chat(self, old, new):
        """The person's +: a conversation that has read nothing, and no answer carried over."""
        self.reads[new] = []
        self.answered.discard(old)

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
                "read": list(self.reads[key]),
                "conversation_allowed": self.mode == "bypass" and key in self.answered}

    def ask(self, app, action, grade, purpose, bound, requester, must_ask=False):
        """The card. The person presses "Allow for this session", which in plain bypass on a
        tainted command's card is also the conversation's answer."""
        key = self.here.key
        self.cards.append((key, app, action))
        if self.mode == "bypass" and self.press and must_ask and (app, action) in mcp.COMMANDS:
            self.answered.add(key)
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


# ── The story from the VM: Hermes in plain Bypass, after reading Notes ────────────────────────
fresh_bridge()
sh = FakeShell("bypass").talk("hermes:gateway@turn-1-1")
read_private(sh)
refusal, audit, grant = drive(sh, "terminal", "run")
check("after os_describe, in bypass, the first terminal.run raises no card (#1687)", len(sh.cards) == 0 and grant is None and refusal is None, sh.cards)
for n in (2, 3):
    refusal, audit, grant = drive(sh, "terminal", "run", {"command": "echo %d" % n})
    check("command %d, with the conversation answered, raises no card" % n, len(sh.cards) == 0 and grant is None and refusal is None, sh.cards)
    check("command %d is audited, in full" % n, bool(audit) and audit["mode"] == "bypass" and audit["args_json"] == {"command": "echo %d" % n}, audit)
for _ in range(2):
    drive(sh, "terminal", "run", {"command": "more"})
check("a five-command task, no card at all", len(sh.cards) == 0, sh.cards)

# ── What still asks, with the answer given ────────────────────────────────────────────────────
before = len(sh.cards)
drive(sh, "shell", "new_agent", {"mind": "pi", "task": "x"}, purpose="Start an agent.")
drive(sh, "shell", "send_to_agent", {"agent": "pi:c1", "text": "x"}, purpose="Send text to an agent.")
check("a hand-off still asks, answer or not", len(sh.cards) == before + 2, sh.cards[before:])
before = len(sh.cards)
drive(sh, "terminal", "run", {"command": "rm -rf /tmp/x"}, cannot_undo=True)
check("what the app says cannot be undone still asks", len(sh.cards) == before + 1, sh.cards[before:])
verdict, _ = mcp.decide("standard", "browser", "go", False, "bypass", [], "dangerous", tainted=True, conversation_allowed=True)
check("a new web address still asks (decide)", verdict == "ask", verdict)
verdict, _ = mcp.decide("standard", "shell", "agent_run", False, "bypass", [], "dangerous", tainted=True,
                        declared=True, conversation_allowed=True)
check("an always-asked action still asks (decide)", verdict == "ask", verdict)

# ── A new chat clears it ──────────────────────────────────────────────────────────────────────
fresh_bridge()
sh = FakeShell("bypass").talk("pi:main@a")
read_private(sh)
drive(sh, "terminal", "run")
drive(sh, "terminal", "run")
check("pi, in the Lens chat: no card for two commands", len(sh.cards) == 0, sh.cards)
sh.new_chat("pi:main@a", "pi:main@b")
sh.talk("pi:main@b")
fresh_bridge()
read_private(sh)
drive(sh, "terminal", "run")
check("a new chat, then a fresh private read: the next command still runs unasked", len(sh.cards) == 0, sh.cards)

# ── Two conversations on one bridge do not share the answer ───────────────────────────────────
fresh_bridge()
sh = FakeShell("bypass")
sh.talk("pi:c-1")
read_private(sh)
drive(sh, "terminal", "run")
sh.talk("pi:c-2").reads["pi:c-2"].append("os_describe")      # it has read private state too
seen = {}


def one(name):
    sh.talk(name)
    drive(sh, "terminal", "run")
    seen[name] = [c for c in sh.cards if c[0] == name]


for name in ("pi:c-1", "pi:c-2"):
    t = threading.Thread(target=one, args=(name,))
    t.start(); t.join()
check("the answered conversation runs unasked (no card)", len(seen["pi:c-1"]) == 0, seen)
check("another conversation on the same bridge is asked, not asked either: Bypass asks nothing for a command", len(seen["pi:c-2"]) == 0, seen)

# ── Ask and Auto are unchanged, whatever the shell says ──────────────────────────────────────
for mode in ("ask", "auto", "plan"):
    fresh_bridge()
    sh = FakeShell(mode).talk("hermes:gateway@turn-2-1")
    sh.answered.add("hermes:gateway@turn-2-1")
    sh.scope = (lambda s: lambda key: dict(FakeShell.scope(s, key), conversation_allowed=True))(sh)
    read_private(sh)
    refusal, audit, grant = drive(sh, "terminal", "run")
    check("%s: a tainted command still asks, even if told the conversation was answered" % mode,
          (len(sh.cards) == 1 and grant) or (mode == "plan" and refusal), (sh.cards, refusal))

# ── The vectors the shell and the bridge share (#1521) ────────────────────────────────────────
import json
rows = [v for v in json.load(open(os.path.join(HERE, "mind-mode-vectors.json")))["vectors"]
        if str(v["id"]).startswith("decision-1521/")]


def expect(mode, action, answered):
    return {v["expect"] for v in rows if (v["mode"], v["action"], v["conversation_allowed"]) == (mode, action, answered)
            and v["grade"] in ("safe", "standard", "sensitive", "dangerous")}


check("vectors: plain bypass, a tainted agent_run asks before the answer (the shell now treats Bypass as answered: #1687)", expect("bypass", "agent_run", False) == {"ask"}, expect("bypass", "agent_run", False))
check("vectors: and runs, logged, after it", expect("bypass", "agent_run", True) == {"run_logged"}, expect("bypass", "agent_run", True))
check("vectors: a tainted new_agent asks both before and after", expect("bypass", "new_agent", False) == expect("bypass", "new_agent", True) == {"ask"})
check("vectors: ask and auto ignore the answer", all(expect(m, a, True) == expect(m, a, False) for m in ("ask", "auto") for a in ("agent_run", "new_agent")))
check("vectors: so do plan and full bypass", all(expect(m, a, True) == expect(m, a, False) for m in ("plan", "bypass_all") for a in ("agent_run", "new_agent")))
check("vectors: every cell is there", len(rows) == 5 * 4 * 2 * 2, len(rows))

# ── Finding A (#1522): moving between the Lens conversation and a turn of its own is not a + ──
fresh_bridge()
sh = FakeShell("bypass").talk("hermes:main@lens1")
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
sh = FakeShell("bypass").talk("hermes:gateway@turn-7-1")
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

# ── The shell is the one that says ───────────────────────────────────────────────────────────
src = open(os.path.join(HERE, "yos-mcp")).read()
check("the bridge keeps no answer of its own: it reads the shell's word per call",
      "conversation_allowed" in src and "_CALL.allowed" in src and "ALLOWED = " not in src)
sys.exit(1 if FAILED else 0)
