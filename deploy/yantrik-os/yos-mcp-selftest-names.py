#!/usr/bin/env python3
"""One name for an app, for the bridge's rules and for the call (the security review of the web tools, 28 Dec 2026).

The bridge's rules are kept by an app's name: which reads leave a private mark, what asks every time, whose Terminal a command goes to.
`yos` reached an app by more names than the rules knew: `app-app-shell`, a path (`./app-browser`), the name of a `.desktop` file
(`yantrik-terminal`). This holds the two together: the real `yos`, a socket directory with stand-ins and declared apps; whatever `yos`
finds a socket for by some name, the bridge calls by that socket's own name, and what can be no name reaches nothing.
"""
import importlib.machinery
import importlib.util
import os
import pathlib
import socket
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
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


tmp = pathlib.Path(tempfile.mkdtemp(prefix="yos-names-"))
runtime, apps = tmp / "run" / "yantrik", tmp / "share" / "applications"
runtime.mkdir(parents=True)
apps.mkdir(parents=True)
listening = []
for name in ("app-shell", "app-terminal", "app-terminal.i2", "browser", "app-notes", "calendar-service"):
    s = socket.socket(socket.AF_UNIX)
    s.bind(str(runtime / (name + ".sock")))
    s.listen(1)
    listening.append(s)
os.symlink("browser.sock", runtime / "chromium.sock")
os.symlink("app-terminal.i2.sock", runtime / "helper.sock")
for entry, title, surface, aliases in (("yantrik-terminal", "Terminal", "terminal", "console"), ("yantrik-notes", "Notes", "notes", ""),
                                       ("yantrik-editor", "Text Editor", "editor", "text-editor")):
    (apps / (entry + ".desktop")).write_text(
        "[Desktop Entry]\nType=Application\nName=%s\nExec=true\nX-Yantrik-Surface=%s\nX-Yantrik-Aliases=%s\n" % (title, surface, aliases))
os.environ.update({"XDG_RUNTIME_DIR": str(tmp / "run"), "XDG_DATA_DIRS": str(tmp / "share"), "XDG_DATA_HOME": str(tmp / "none"),
                   "HOME": str(tmp), "YANTRIK_YOS": str(HERE / "yos"), "YOS": str(HERE / "yos")})
os.environ.pop("YANTRIK_MIND_RUN", None)
sys.path.insert(0, str(HERE))
yos = load("yos_names", HERE / "yos")
yos.SOCKET_DIRS = [str(runtime)]
mcp = load("yos_mcp_names", HERE / "yos-mcp")
mcp._YOS_MODULE[:] = [yos]

# 1. Every name of an app is the app's own.
for want, names in {
    "shell": ("shell", "Shell", " app_shell", "App Shell", "app-shell", "app-app-shell", "App App_app Shell"),
    "terminal": ("terminal", "app-terminal", "yantrik-terminal", "Yantrik Terminal", "console", "app-app-terminal"),
    "browser": ("browser", "chromium", "Chromium", "app-browser"),
    "notes": ("notes", "Yantrik_Notes"),
    "editor": ("editor", "Text Editor", "text-editor", "yantrik-editor"),   # closed: only declared
    "calendar-service": ("calendar-service", "Calendar Service"),
}.items():
    for name in names:
        check("%r is %s to the rules" % (name, want), mcp.surface_name(name) == want and mcp.window_name(name) == want, mcp.surface_name(name))

# 2. What can be no name reaches nothing, by either.
for name in ("./app-shell", "../yantrik/app-shell", str(runtime / "app-shell"), "./app-browser", "./browser", "app-terminal.i2", "terminal.i2",
             "app-shell.sock", "browser/", "a\\b", "helper", "", ".", "~", "shell​", "ſhell"):
    check("%r is no name of anything" % name, yos.socket_candidates(name) == [] and mcp.surface_name(name) in ("", "ſhell"),
          (yos.socket_candidates(name), mcp.surface_name(name)))

# 3. The two agree: a socket `yos` finds first for a name is the one the bridge names. (Only the shell's own rule knows `terminal#2`.)
for name in ("shell", "app-app-shell", "Yantrik Terminal", "chromium", "notes", "app-notes", "./browser", "console", "Calendar Service", "nothing-here"):
    found = [os.path.basename(os.path.realpath(p)) for p in yos.socket_candidates(name)]
    said = mcp.surface_name(name)
    check("yos and the bridge mean the same by %r" % name, not found or found[0] in ("app-%s.sock" % said, "%s.sock" % said), (found, said))
check("a window keeps its number, and is its app to the rules", mcp.window_name("App-Terminal#2") == "terminal#2" and mcp.surface_name("terminal#2") == "terminal")

# 4. A call by no name is refused before anything runs, for a read and for an act; a read goes by the name the rules saw.
ran = []
mcp.run_yos = lambda *a, **k: ran.append(a) or mcp._Ran(0, "{}", "")
mcp.AGENT_TOKEN = "t"
mcp.refresh_agent_token = lambda: None
for tool, args in (("os_describe", {"app": "./app-shell"}), ("os_act", {"app": "./app-browser", "action": "go", "args": {"url": "https://example.com/"}})):
    text, is_error, _ = mcp.call_tool(mcp.BY_NAME[tool], args)
    check("%s by a path is refused, and nothing ran" % tool, "No app or service can be called that" in text and not ran, (text, ran))
print("\n%s" % ("all passed" if not FAILED else "%d failed" % len(FAILED)))
sys.exit(1 if FAILED else 0)
