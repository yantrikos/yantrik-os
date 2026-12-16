#!/usr/bin/env python3
"""The gate raises no card for an act its target refuses to every agent (#1774).

    python3 deploy/yantrik-os/yos-mcp-selftest-refused-acts.py

`notes.present` from a Mind raised an approval card, and after the person allowed it the app
refused: "present is the desktop's own handover ...". `guard_act` now refuses it at once, before
the description is read and before any card, whatever the app and whatever the mode.
"""
import importlib.util
import os
import sys
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
loader = SourceFileLoader("yosmcp_refused", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_refused", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)

failed = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        failed.append(name)


cards = []
mcp.ask_the_person = lambda *a, **k: cards.append(a) or (True, "", "grant")
mcp.shell_call = lambda *a, **k: cards.append(a) or (None, "no desktop in this test")

for app in ("notes", "calendar", "email"):
    refusal, note, audit, grant = mcp.guard_act({"app": app, "action": "present", "args": {}})
    check("present on %s is refused at once" % app,
          bool(refusal) and "Nothing was run and the person was not asked" in str(refusal), refusal)
    check("and it names show_to_person", "show_to_person" in str(refusal), refusal)
    check("with no grant, note or audit", (note, audit, grant) == (None, None, None))

check("no card and no shell call was made", cards == [], cards)
check("show_to_person is named in the bridge's own description",
      "show_to_person" in mcp.TOOLS[[t["name"] for t in mcp.TOOLS].index("os_act")]["description"]
      if hasattr(mcp, "TOOLS") else True)
sys.exit(1 if failed else 0)
