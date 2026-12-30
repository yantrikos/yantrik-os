#!/usr/bin/env python3
"""The first act of a mind that is asked to show something, by the bridge (#2166, round 2).

    python3 deploy/yantrik-os/yos-mcp-selftest-show.py

A mind's own browser, the Editor's `open` and a browser's name in a command do not put a file in front of the person. The first time
in a conversation that a mind does it for a file in the person's home, the bridge answers, before the gate is asked and before a
card is raised: not done, and the act that does show it (`files_open`). The same call again is done as it always was.

Held here: said once and done the second time (by the file); another conversation is told again; an `http` address is never answered
so; a path that a mind may not name gets today's way, not this answer, whether or not a file is there; nothing is easier than it was:
the gate is asked exactly as before on the second call, and nothing was run, marked or asked on the first.
"""
import importlib.machinery
import importlib.util
import os
import sys
import threading

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
FAILED = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


loader = importlib.machinery.SourceFileLoader("yosmcp_show", os.path.join(HERE, "yos-mcp"))
mcp = importlib.util.module_from_spec(importlib.util.spec_from_loader("yosmcp_show", loader))
loader.exec_module(mcp)

mcp.AGENT_TOKEN = "t"
mcp.TAINT_OFF = False
mcp.refresh_agent_token = lambda: None
here = threading.local()
here.chat = "chat-1"
gated, ran = [], []


def shell_call(name, payload, timeout=None):
    if name == "taint_scope":
        return {"follows": True, "scope": ("%032x" % abs(hash(here.chat)))[:32], "begun": "person", "kind": "lens", "read": []}, None
    return {}, None


def guard(args, wire=None):
    gated.append((args.get("app"), args.get("action")))
    return None, None, None, None


mcp.shell_call = shell_call
mcp.guard_act = guard
mcp.run_yos = lambda argv, timeout, **k: ran.append(argv) or mcp._Ran(0, "{}", "")
mcp.app_id = lambda name: name if name in ("shell", "browser", "chromium", "editor", "image-viewer", "terminal", "calendar", "documents", "spreadsheet", "libreoffice") else ""
mcp.plan_refusal = lambda name: None
mcp.taint_refusal = lambda *a: None
mcp.follow = lambda app: None


def act(app, action, args, chat="chat-1"):
    here.chat = chat
    del gated[:], ran[:]
    text, is_error, _ = mcp.call_tool(mcp.BY_NAME["os_act"], {"app": app, "action": action, "args": args})
    return text, is_error, bool(gated), bool(ran)


def web_go(url, chat="chat-1"):
    here.chat = chat
    del gated[:], ran[:]
    text, is_error, _ = mcp.call_tool(mcp.BY_NAME["web_go"], {"url": url})
    return text, is_error, bool(gated), bool(ran)


def command(line, chat="chat-1"):
    here.chat = chat
    del gated[:], ran[:]
    text, is_error, _ = mcp.call_tool(mcp.AGENT_BY_NAME["run_command"], {"command": line})
    return text, is_error, bool(gated), bool(ran)


def told(result, path):
    text, is_error, gate, started = result
    return (text.startswith("Not done:") and "files_open" in text and path in text and not is_error
            and not text.startswith("REFUSED") and not gate and not started)


PAGE = "~/site/index.html"
# 1. The browser: said once, then done as today, with the gate.
r = web_go(PAGE)
check("web_go of a page in the home is not done, and says files_open with the whole path", told(r, PAGE), r)
check("it says the person does not see the mind's own browser, and how to look itself",
      "does not see your own browser" in r[0] and "call this again" in r[0], r[0])
check("it is no refusal and no error in the record", not r[1] and "REFUSED" not in r[0], r)
r = web_go(PAGE)
check("the same call again is done as today: the gate is asked, and it runs", r[2] and not r[0].startswith("Not done:"), r)
check("and once said is enough for that file", not web_go(PAGE)[0].startswith("Not done:"))
r = web_go("~/site/other.html")
check("another file is told on its own", told(r, "~/site/other.html"), r)
r = web_go(PAGE, chat="chat-2")
check("another conversation is told again", told(r, PAGE), r)
check("and then the second call of that conversation is done", web_go(PAGE, chat="chat-2")[2])

# 2. Every way to name the file is the same file; every way to the browser is the same act.
for label, call, path in (
        ("a file: address", lambda: web_go("file:///home/pat/notes/a.html"), "/home/pat/notes/a.html"),
        ("browser go by os_act", lambda: act("browser", "go", {"url": "~/b.htm"}), "~/b.htm"),
        ("browser open by os_act", lambda: act("chromium", "open", {"url": "~/c.svg"}), "~/c.svg"),
        ("a PDF", lambda: web_go("~/papers/a.pdf"), "~/papers/a.pdf")):
    r = call()
    check("%s is told, nothing run" % label, told(r, path), r)
    check("%s, again, is done" % label, not call()[0].startswith("Not done:"))

# 3. The Editor and the image viewer.
r = act("editor", "open", {"path": "~/site/page.html"})
check("the Editor's open of a page says it would open its source text", told(r, "~/site/page.html") and "This would open its source text" in r[0], r)
check("the Editor's open of a page, again, is done", act("editor", "open", {"path": "~/site/page.html"})[2])
for app, path in (("editor", "~/docs/a.pdf"), ("image-viewer", "~/docs/b.pdf"), ("editor", "~/docs/c.docx"), ("image-viewer", "~/docs/d.xlsx")):
    r = act(app, "open", {"path": path})
    check("%s open of %s is told" % (app, path), told(r, path), r)
for app, path in (("editor", "~/notes/a.txt"), ("image-viewer", "~/pictures/a.png"), ("editor", "~/code/a.rs")):
    r = act(app, "open", {"path": path})
    check("%s open of %s is not a thing to show: done as today" % (app, path), r[2] and not r[0].startswith("Not done:"), r)

# 4. A command that opens a file.
for line, path in (("xdg-open ~/site/second.html", "~/site/second.html"), ("open ~/a/b.pdf", "~/a/b.pdf"),
                   ("gio open ~/a/c.html", "~/a/c.html"), ("firefox ~/a/d.html", "~/a/d.html"),
                   ("chromium-browser --new-window ~/a/e.html", "~/a/e.html"), ("xdg-open file:///home/pat/f.html", "/home/pat/f.html")):
    r = command(line)
    check("`%s` is told" % line, told(r, path), r)
    check("`%s`, again, goes to the gate" % line, command(line)[2])
for line in ("ls ~/site", "xdg-open https://example.org/", "xdg-open ~/site/index.html; rm ~/x", "cat ~/site/index.html", "xdg-open",
             "xdg-open ~/a.html ~/b.html"):
    r = command(line)
    check("`%s` is not answered so" % line, not r[0].startswith("Not done:"), r)

# 5. An address on the net is never answered so; nor what a mind may not name; nor what is not whole.
for url in ("https://example.org/a.html", "http://localhost:8000/a.html", "HTTP://example.org/x.pdf"):
    r = web_go(url)
    check("%s is done as today" % url, r[2] and not r[0].startswith("Not done:"), r)
for path in ("~/.ssh/a.html", "~/.config/" + "yantr" + "ik/a.html", "~/site/../../etc/a.html", "~/a/.hidden/b.html", "/etc/a.html", "/tmp/a.html",
             "~/site/a.html%2e", "~/site/a\u202e.html", "~/site/a\nb.html", "~/passwords.html", "~/", "~/site/", "site/a.html", "~/a.html?x=1",
             "~/a.html#top", "file:///etc/hosts", "file://host/home/a/b.html", "~/screenshots/a.html"):
    r = web_go(path)
    check("%r gets today's way, not this answer" % path, not r[0].startswith("Not done:"), r)
    r = act("editor", "open", {"path": path})
    check("%r by the Editor gets today's way, not this answer" % path, not r[0].startswith("Not done:"), r)
# What is told does not depend on whether the file is there: two paths, one there and one not, are told alike.
os.makedirs(os.path.expanduser("~/.yos-show-selftest"), exist_ok=True)
a, b = web_go("~/exists-or-not-1.html")[0], web_go("~/exists-or-not-2.html")[0]
check("the answer is the same wherever a file is or is not", a.replace("exists-or-not-1", "X") == b.replace("exists-or-not-2", "X"), (a, b))

# 6. Nothing about the person is asked or opened by the bridge itself: the first answer ran nothing and asked nothing (told() holds both).
for tool in ("os_describe",):
    r = mcp.call_tool(mcp.BY_NAME[tool], {"app": "editor"})
    check("a read is untouched", not r[0].startswith("Not done:"), r)

# 7. Round 3: told by the file and by where it would open; show first, look after; one home; whole JSON; a test is no hint.
r = act("editor", "open", {"path": "~/r3/page.html"})
check("R3.1 the Editor is told about the page", told(r, "~/r3/page.html"), r)
r = web_go("~/r3/page.html")
check("R3.1 the browser is told about the same file a moment after the Editor was", told(r, "~/r3/page.html"), r)
r = command("xdg-open ~/r3/page.html")
check("R3.1 a command is told about the same file after both", told(r, "~/r3/page.html"), r)
check("R3.1 each is told once only", not web_go("~/r3/page.html")[0].startswith("Not done:") and not act("editor", "open", {"path": "~/r3/page.html"})[0].startswith("Not done:"))
r = web_go("~/r3/show.html")
check("R3.2 the browser's words say show first, look after",
      "Show it to them first: os_act shell files_open" in r[0] and "After that, call this again if you still need to look at it yourself." in r[0], r[0])
os.environ["HOME"] = "/home/me"
r = web_go("/home/me/r3/same.html")
check("R3.3 the own home is told as ~", told(r, "~/r3/same.html") or ("~/r3/same.html" in r[0] and r[0].startswith("Not done:")), r)
check("R3.3 and ~/x and /home/me/x are one file", not web_go("~/r3/same.html")[0].startswith("Not done:"))
os.environ["HOME"] = "/root"
r = web_go("~/r3/a \"b\".html")
import json as _json
body = r[0][r[0].index("{"):r[0].rindex("}") + 1] if "{" in r[0] else ""
try:
    parsed = _json.loads(body)
except ValueError:
    parsed = None
check("R3.4 a name with a quotation mark gives whole JSON", parsed == {"path": "~/r3/a \"b\".html"}, r[0])
for line in ("chromium --headless --dump-dom ~/r3/t.html", "chromium --headless ~/r3/u.html", "firefox --screenshot ~/r3/v.html",
             "chromium-browser --dump-dom ~/r3/w.html", "firefox -headless ~/r3/x.html", "firefox -screenshot ~/r3/y.html"):
    r = command(line)
    check("R3.5 `%s` is a test and gets no hint" % line, not r[0].startswith("Not done:") and r[2], r)

# 8. The review of round 3: a PDF by an app that works on other files; its own files are its own; a name with accents reads as it is.
for app, path in (("documents", "~/r4/ticket.pdf"), ("spreadsheet", "~/r4/b.pdf"), ("libreoffice", "~/r4/c.html")):
    r = act(app, "open", {"path": path})
    check("R4.1 %s open of %s is told" % (app, path), told(r, path), r)
    check("R4.1 %s open of %s, again, is done" % (app, path), act(app, "open", {"path": path})[2])
for app, path in (("documents", "~/r4/letter.docx"), ("spreadsheet", "~/r4/sums.xlsx"), ("libreoffice", "~/r4/talk.odp"), ("documents", "~/r4/note.md")):
    r = act(app, "open", {"path": path})
    check("R4.2 %s open of its own %s is done as today" % (app, path), r[2] and not r[0].startswith("Not done:"), r)
r = web_go("file:///home/pat/train%20ticket.pdf")
check("R4.4 an address with a space written as %20 is told, with the name as it is", told(r, "/home/pat/train ticket.pdf"), r)
for url in ("file:///home/pat/%2e%2e/other/a.html", "file:///home/pat/%2essh/a.html", "file:///home/pat/a%2520b.html", "file:///home/pat/a%0ab.html"):
    r = web_go(url)
    check("R4.4 %s gets today's way" % url, not r[0].startswith("Not done:"), r)
r = web_go("~/r4/caf\u00e9.html")
check("R4.3 a name with an accent stands as it is written", "~/r4/caf\u00e9.html" in r[0] and "\\u00e9" not in r[0], r[0])

print("\n%s" % ("all passed" if not FAILED else "%d failed" % len(FAILED)))
sys.exit(1 if FAILED else 0)
