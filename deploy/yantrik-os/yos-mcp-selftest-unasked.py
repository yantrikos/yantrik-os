#!/usr/bin/env python3
"""The notice before an unasked act's answer: in full the first time in a turn, one short line after (#2153).

    python3 deploy/yantrik-os/yos-mcp-selftest-unasked.py

In Bypass every act's answer began with four lines saying nobody had been asked, so a turn of ten acts carried it ten times. The
bridge cannot see the person's turn from where it runs, so a turn is what it can see: calls close together, in one scope. A pause
longer than UNASKED_TURN_GAP or another scope begins one again, so the failure it can have is a full notice too many, never a
first one missing.
"""
import importlib.machinery
import importlib.util
import os
import pathlib
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
FAILED = []


def check(what, ok, got=None):
    if not ok:
        FAILED.append(what)
    print("%s %s%s" % ("ok  " if ok else "FAIL", what, "" if ok else "  -- %r" % (got,)))


tmp = pathlib.Path(tempfile.mkdtemp(prefix="yos-unasked-"))
os.environ.update({"XDG_RUNTIME_DIR": str(tmp / "run"), "XDG_DATA_HOME": str(tmp / "none"), "HOME": str(tmp)})
os.environ.pop("YANTRIK_MIND_RUN", None)
loader = importlib.machinery.SourceFileLoader("yos_mcp_unasked", str(HERE / "yos-mcp"))
module = importlib.util.module_from_spec(importlib.util.spec_from_loader("yos_mcp_unasked", loader))
loader.exec_module(module)

note = getattr(module, "unasked_note", None)
check("the bridge has one place that writes the notice", callable(note))
if not callable(note):
    print("\n1 check(s) failed")
    sys.exit(1)

FULL_END = "Report it as something you did, not as something you were permitted."
gap = module.UNASKED_TURN_GAP


def say(at, scope="lens:1", mode="bypass_all", app="shell", action="open_app", covered=False, standing=False):
    return note(mode, covered, standing, app, action, now=at, scope=scope)


first = say(100.0)
check("the first act of a turn gets the whole notice", first.startswith("Nobody was asked about this. The desktop is in `bypass_all` mode") and first.endswith(FULL_END), first)
check("and it still says what the record is and where to read it", "record of unasked actions" in first and "mode chip" in first, first)

second = say(103.0)
check("the second, a few seconds later, is one short line", "\n" not in second and len(second) < 200, second)
check("that still says nobody was asked and that it is on the record",
      second.startswith("Nobody was asked about this") and "record of unasked actions" in second, second)
check("and names the mode", "bypass_all" in second, second)
for i in range(4):
    check("and so is the %dth" % (i + 3), say(106.0 + 3 * i) == second)

check("after a pause longer than the gap a turn begins again, in full", say(106.0 + 12 + gap + 1) == first)
check("a call that follows soon after is short again", say(106.0 + 12 + gap + 4) == second)
check("another scope is another turn, in full", say(106.0 + 12 + gap + 6, scope="turn:9") == first)
check("and the short one is for that scope now", say(106.0 + 12 + gap + 8, scope="turn:9") == second)
check("the first is never missing: the whole notice is never replaced by the short one for a new scope", say(1000.0, scope="lens:2") == first)

# Where the bridge can see the person's turn it is a scope of its own: the desktop moves `_SCOPE` with the conversation, and the
# bridge reads it again before it decides the notice is the short one, so a new turn within the gap is whole again.
moved = {"to": "turn:21"}
def read_scope():
    module._SCOPE["id"], module._SCOPE["kind"] = moved["to"], "turn"
module.sync_scope = read_scope
module._SCOPE["id"] = "turn:20"
whole = module.unasked_note("bypass_all", False, False, "shell", "open_app", now=5000.0)
short_again = module.unasked_note("bypass_all", False, False, "shell", "open_app", now=5001.0)
check("the same turn, read again, stays short", "\n" not in short_again, short_again)
moved["to"] = "turn:22"
new_turn = module.unasked_note("bypass_all", False, False, "shell", "open_app", now=5002.0)
check("a new turn seen by the bridge, a second later, is whole again", new_turn == whole and new_turn.endswith(FULL_END), new_turn)
check("and that read left the call's own state as it was", getattr(module._CALL, "unread", False) is False)

# What the grant says is kept in both.
granted_first = say(2000.0, scope="s3", covered=True)
check("a session rule is named in the whole notice", "they have allowed shell.open_app for this session" in granted_first, granted_first)
granted_next = say(2002.0, scope="s3", covered=True)
check("and in the short one", "shell.open_app" in granted_next and "\n" not in granted_next, granted_next)
standing = say(3000.0, scope="s4", standing=True)
check("an administrator's rule is named", "administrator allows shell.open_app" in standing, standing)

# What reads the whole notice for a command's answer still does.
short = module.short_note(first)
check("a command's one-line form still works from the whole notice", short.startswith("(Ran without asking anyone:"), short)

print()
if FAILED:
    print("%d check(s) failed: %s" % (len(FAILED), ", ".join(FAILED)))
    sys.exit(1)
print("all checks passed")
