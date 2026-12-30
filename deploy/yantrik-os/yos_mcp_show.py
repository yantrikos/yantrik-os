"""A mind that opens a file for itself is told once, before anybody is asked, that the person does not see it (#2166, round 2).

The mind's own browser, the Editor's and the image viewer's `open`, and a browser or `xdg-open` in a command put nothing in front of
the person. A mind asked to show a file reaches for them first and costs the person a card for nothing. So the first time in a
conversation that it does this for a file in the person's home, the bridge answers instead of asking the gate: not done, and the act
that does show the file (`files_open`). The same call again goes on as it always did.

What this never does: allow anything, leave a mark out, open anything, or run anything. It reads the call's own words and nothing
else, never the disk, so what it says does not depend on whether a file is there. A path the shell would not let a mind name (a
hidden place, a way out of the folder, a name that hides characters) is not answered here: it gets the answer it got before.
"""
import json
import os
import re
import shlex
import threading
import urllib.parse

BROWSER_NAMES = {"browser", "chromium"}
EDITORS = {"editor", "text-editor", "image-viewer", "photos"}
# Apps that open their own kind of file to work on it; what is not theirs (a page, a PDF) they are asked for only to show it.
WORKERS = {"documents", "document-editor", "libreoffice", "spreadsheet", "presentation"}
PAGES = (".html", ".htm", ".svg")                      # `show_file::PAGE_TYPES`
OFFICE = (".docx", ".doc", ".odt", ".xlsx", ".xls", ".ods", ".pptx", ".ppt", ".odp", ".rtf")
SHOWN = PAGES + (".pdf",) + OFFICE + (".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".txt", ".md", ".csv", ".json", ".log")
# What the shell keeps from a mind whatever the name (`PROTECTED`, secrets, the person's screen): a word of it anywhere in the path and
# nothing is said here. Only ever fewer answers, never more.
KEPT_WORDS = ("passw", "secret", "token", "credential", "private", "keyring", "screenshot", "screen-rec", "recording", "wallet",
              "id_rsa", "id_ed25519", "memory.db", "cookie", "history", "login", "keys")
BROWSERS = {"xdg-open", "open", "gnome-open", "kde-open", "sensible-browser", "x-www-browser", "firefox", "chromium", "chromium-browser",
            "google-chrome", "google-chrome-stable", "chrome", "brave", "brave-browser", "epiphany", "falkon", "vivaldi", "librewolf"}
TESTING = ("headless", "dump-dom", "screenshot")   # a browser run as a test shows nothing and is no hint; with one dash or two
SHELL_SYNTAX = re.compile(r"[;&|<>`$()\n\\*?{}]")

SHOW = "os_act shell files_open %s"
BROWSER_WORDS = ("Not done: the person does not see your own browser. Show it to them first: " + SHOW +
                 ". After that, call this again if you still need to look at it yourself.")
EDITOR_PAGE_WORDS = ("Not done: This would open its source text. To show the page to the person: " + SHOW +
                     ". To edit its text, call this again.")
OWN_TOOL_WORDS = ("Not done: this opens it in your own tool, and the person does not see it shown. To show it to them: " + SHOW +
                  ". To open it yourself, call this again.")

_LOCK = threading.Lock()
_TOLD = set()      # (conversation, where it would open, file) said once


def home_file(text):
    """The whole path of a plain file in the person's home as `~/…` or `/home/<name>/…`, from a path or a `file:` address; else None.

    Plain is: every part visible, none hidden, none `.` or `..`, no query or fragment or `%` escape, a name with a type, and no word
    of what a mind is kept from. Said of the words only: nothing on disk is read."""
    if not isinstance(text, str):
        return None
    # An address writes a space as `%20`; a name with a real `%` in it is not answered here, as before.
    path = urllib.parse.unquote(text[len("file://"):]) if text.lower().startswith("file://") else text
    if text != text.strip() or not path or any(ch in path for ch in "%?#\\") or path.startswith("//"):
        return None
    if any(not ch.isprintable() or (ch.isspace() and ch != " ") for ch in path):
        return None
    if not (path.startswith("~/") or re.match(r"^/home/[^/ ]+/", path)):
        return None
    parts = path.split("/")[1:] if path.startswith("~/") else path.split("/")[3:]
    if not parts or any(p in ("", ".", "..") or p.startswith(".") or p != p.strip() for p in parts):
        return None
    if not parts[-1].lower().endswith(SHOWN) or len(path) > 400:
        return None
    lowered = path.lower()
    if any(word in lowered for word in KEPT_WORDS) or any(not ch.isascii() and not ch.isalnum() and ch not in " -_.," for ch in path):
        return None
    home = os.path.expanduser("~").rstrip("/")
    return "~" + path[len(home):] if home and path.startswith(home + "/") else path


def _command_file(command):
    """The one file a command line opens with a browser or `xdg-open`; None for any other line, or for a line that does more."""
    if not isinstance(command, str) or SHELL_SYNTAX.search(command):
        return None
    try:
        words = shlex.split(command)
    except ValueError:
        return None
    if not words or words[0].rsplit("/", 1)[-1] not in BROWSERS and not (words[0] == "gio" and words[1:2] == ["open"]):
        return None
    rest = words[2:] if words[0] == "gio" else words[1:]
    if any(w.startswith("-") and w.lstrip("-").split("=", 1)[0] in TESTING for w in rest):
        return None
    files = [w for w in rest if not w.startswith("-")]
    return home_file(files[0]) if len(files) == 1 else None


def wanted(app, action, args):
    """(path, words) when this call opens a file in the person's home for the mind itself, in the way that does not show it; else None."""
    app, action = str(app or ""), str(action or "")
    if not isinstance(args, dict):
        return None
    if app in BROWSER_NAMES and action in ("go", "open"):
        path = home_file(args.get("url") if "url" in args else args.get("path"))
        return (path, BROWSER_WORDS) if path else None
    if app in EDITORS and action == "open":
        path = home_file(args.get("path"))
        if not path:
            return None
        lower = path.lower()
        if lower.endswith(PAGES):
            return path, (EDITOR_PAGE_WORDS if app in ("editor", "text-editor") else OWN_TOOL_WORDS)
        return (path, OWN_TOOL_WORDS) if lower.endswith((".pdf",) + OFFICE) else None
    if app in WORKERS and action == "open":
        path = home_file(args.get("path"))
        return (path, OWN_TOOL_WORDS) if path and path.lower().endswith(PAGES + (".pdf",)) else None
    if (app, action) in (("terminal", "run"), ("shell", "agent_run")):
        path = _command_file(args.get("command"))
        return (path, BROWSER_WORDS) if path else None
    return None


def answer_for(conversation, app, action, args, told=None):
    """The words to answer this call with instead of doing it, the first time in this conversation for this file; else None.

    `told` is the record of what was said, `(conversation, path)` pairs; by default the bridge's own."""
    found = wanted(app, action, args)
    if found is None:
        return None
    path, words = found
    where = "editor" if app in EDITORS or app in WORKERS else "command" if app in ("terminal", "shell") else "browser"
    key = (conversation, where, path)
    with _LOCK:
        record = _TOLD if told is None else told
        if key in record:
            return None
        record.add(key)
    return words % json.dumps({"path": path}, ensure_ascii=False)


def forget():
    with _LOCK:
        _TOLD.clear()
