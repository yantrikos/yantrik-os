#!/usr/bin/env python3
"""A mind that is asked to show something reaches for the right act first (#2166).

    python3 deploy/yantrik-os/yos-mcp-selftest-first-act.py

Only descriptions are held here, and what they cost. (1) Every tool of the mind's own browser says in its
first words that it is the mind's own browser, which the person does not see. (2) `files_open` begins with
showing a file to the person, and `browser.go` says to use it for that. (3) The Editor's `open` says that a
page opens there as its source text, for editing. (4) Together they are not one byte longer than they were
before #2166 (the counter is the one the describe-budget selftest uses: UTF-8 bytes; about 4 to a token).
"""
import ast
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path.insert(0, HERE)
import yos_mcp_web  # noqa: E402

# The bytes of these descriptions on main with #2154 in it, before #2166: the browser's tools (yos_mcp_web.py), files_open
# (control_files.rs), the browser's `go` (service.py), the Editor's `open` (documents.rs).
BEFORE = {"web": 4382, "files_open": 678, "browser_go": 152, "editor_open": 155}
OWN_BROWSER = "Own browser (unseen): "
FAILED = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


def size(text):
    return len(text.encode("utf-8"))


def read(*path):
    with open(os.path.join(ROOT, *path), encoding="utf-8") as f:
        return f.read()


def rust_string(source, start):
    """The Rust string literal that begins at `start` (just after its opening quote), `\\`-continuations and escapes read."""
    out, i = [], start
    while source[i] != '"':
        if source[i] == "\\":
            nxt = source[i + 1]
            if nxt == "\n":
                i += 2
                while source[i] in " \t":
                    i += 1
                continue
            out.append({"n": "\n", '"': '"', "\\": "\\"}.get(nxt, nxt))
            i += 2
            continue
        out.append(source[i])
        i += 1
    return "".join(out)


def web_tools():
    for value in vars(yos_mcp_web).values():
        if isinstance(value, list) and value and isinstance(value[0], dict) and "name" in value[0]:
            return value
    raise SystemExit("the browser's tool list is not where it was")


def files_open():
    source = read("crates", "yantrik-ui", "src", "control_files.rs")
    return rust_string(source, source.index('Action::new("files_open", "') + len('Action::new("files_open", "'))


def editor_open():
    source = read("apps", "text-editor", "src", "intents", "documents.rs")
    at = source.index('"open",')
    return rust_string(source, source.index('"', at + len('"open",')) + 1)


def browser_go():
    tree = ast.parse(read("apps", "browser", "yantrik_browser", "service.py"))
    for node in ast.walk(tree):
        if isinstance(node, ast.FunctionDef) and node.name == "go":
            return " ".join(ast.get_docstring(node).split())
    raise SystemExit("the browser's go is not where it was")


tools = web_tools()
for tool in tools:
    check("%s says it is the mind's own browser first" % tool["name"], tool["description"].startswith(OWN_BROWSER), tool["description"][:60])
go = next(t for t in tools if t["name"] == "web_go")["description"]
check("web_go directs web links to show_web_page", "show_web_page" in go, go)
check("web_go directs local files to files_open", "files_open" in go, go)

opened = files_open()
check("files_open begins with showing a file to the person", opened.startswith("Show a file to the person"), opened[:60])
check("files_open's first sentence is short enough for a card", len(re.split(r"(?<=[.?!])\s", opened)[0]) <= 90, opened[:120])
check("files_open says a look of its own is not needed", "no look of your own" in opened, opened)
check("browser.go says to show the person a page with files_open", "files_open" in browser_go(), browser_go())
check("the Editor's open of a page says it is its source text, for editing",
      "its source text, for editing" in editor_open(), editor_open())

def first_sentence(text):
    return re.split(r"(?<=[.?!])\s", text)[0]


# Acts with a card that a person meets in Mail and Files, whose first sentence was over 90 characters (a card
# reads it as its summary). Their own questions are not written yet; the first sentence is what a card quotes.
source = read("apps", "email", "src", "intents.rs")
compose = rust_string(source, source.index('"compose",') + len('"compose",') + source[source.index('"compose",') + len('"compose",'):].index('"') + 1)
source = read("crates", "yantrik-ui", "src", "control_files.rs")
folder = rust_string(source, source.index('"files_new_folder",') + source[source.index('"files_new_folder",'):].index('"', 20) + 1)
for name, text in (("mail compose", compose), ("files_new_folder", folder)):
    check("%s has a first sentence of at most 90 characters" % name, len(first_sentence(text)) <= 90, first_sentence(text))
check("compose still sends a mail to send_mail", "send_mail" in compose, compose)
check("files_new_folder still says what it answers", "`created` or `existed`" in folder and "`made_parents`" in folder, folder)

now = {"web": sum(size(t["description"]) for t in tools), "files_open": size(opened),
       "browser_go": size(browser_go()), "editor_open": size(editor_open())}
for key in BEFORE:
    print("     %-12s before %5d  now %5d" % (key, BEFORE[key], now[key]))
print("     %-12s before %5d  now %5d" % ("in sum", sum(BEFORE.values()), sum(now.values())))
check("together they are not longer than before", sum(now.values()) <= sum(BEFORE.values()), now)

print("\n%d failed" % len(FAILED) if FAILED else "\nall ok")
sys.exit(1 if FAILED else 0)
