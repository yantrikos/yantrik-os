#!/usr/bin/env python3
"""A mind whose door has no perception socket is not offered os_perception, and reading it starts nothing (#2153).

    python3 deploy/yantrik-os/yos-perception-door-selftest.py

The transport leaves perception off the mind door on purpose (`mind_door::DOORS`: it streams the person's file activity). The tool
was offered all the same: each call asked the desktop to start the service, then said "could not start it", which is not true. Here
the real `yos` and the real `yos-mcp` are loaded; nothing reaches a desktop.
"""
import contextlib
import importlib.machinery
import importlib.util
import io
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


def load(name, path):
    loader = importlib.machinery.SourceFileLoader(name, str(path))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader(name, loader))
    loader.exec_module(module)
    return module


tmp = pathlib.Path(tempfile.mkdtemp(prefix="yos-door-"))
door = tmp / "door"
door.mkdir()
person = {"XDG_RUNTIME_DIR": str(tmp / "run"), "XDG_DATA_HOME": str(tmp / "none"), "HOME": str(tmp)}
os.environ.update(person)
os.environ.pop("YANTRIK_MIND_RUN", None)
os.environ.pop("YANTRIK_AGENT_TOKEN", None)
yos = load("yos_door", HERE / "yos")
mcp = load("yos_mcp_door", HERE / "yos-mcp")


def names():
    return [t["name"] for t in mcp.offered()]


# On the person's own desktop nothing changes.
check("the person's bridge offers os_perception", "os_perception" in names(), names())

# At the mind door: the door's directory is the only place it looks, and it holds no perception socket.
os.environ["YANTRIK_MIND_RUN"] = str(door)
check("a mind at the door is not offered os_perception", "os_perception" not in names(), names())
check("but still its other tools", "os_describe" in names() and "os_act" in names(), names())

asked = []
real_start = yos.started_on_demand
yos.started_on_demand = lambda name, **kw: asked.append(name) or False
out, err = io.StringIO(), io.StringIO()
with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
    yos.cmd_perception([])
said = out.getvalue()
check("reading it anyway does not start the service", asked == [], asked)
check("it says plainly that this mind may not read that record", "may not read" in said, said)
check("and does not say the desktop could not start it", "could not start" not in said, said)
check("with nothing on stderr", err.getvalue() == "", err.getvalue())

# Where a perception socket is on the door, the read goes on as it did.
os.environ["YANTRIK_MIND_RUN"] = str(door)
yos.started_on_demand = lambda name, **kw: asked.append(name) or real_start(name, **kw)
yos.is_up = lambda name: name == "perception"
yos.call = lambda *a, **k: {"observations": [], "next_seq": 0, "missed": 0}
asked.clear()
out = io.StringIO()
with contextlib.redirect_stdout(out):
    try:
        yos.cmd_perception([])
    except Exception as e:  # the stand-in feed is bare; only that it was read matters
        out.write("read: %r" % (e,))
check("a door that has the socket is read", "0 held" in out.getvalue() or "read:" in out.getvalue(), out.getvalue())
check("and nothing is started for it", asked == ["perception"] and "could not start" not in out.getvalue(), asked)

print()
if FAILED:
    print("%d check(s) failed: %s" % (len(FAILED), ", ".join(FAILED)))
    sys.exit(1)
print("all checks passed")
