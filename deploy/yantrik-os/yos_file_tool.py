#!/usr/bin/python3
"""read_file and change_file, as one small program (#1956, step 4).

Yantrik Mind reads and changes files with two tools. They are not a second way into the machine:
the bridge (`yos-mcp`) turns each call into ONE command line, `shell_line` below, and sends it
through the road `run_command` takes: the same card, grade, taint, sandbox and records. This file
is what that command runs, inside the sandbox. It is never imported by the bridge to do the work.

The request is data. It travels as one line of JSON in a quoted here-document, so a file name or
text with quotes, `$(...)`, newlines or a leading `-` is only text; the line also says, readably,
which file and what change (it is what the person's card shows).

The text functions are pure and stand alone, standard library only, so a program outside the
desktop may import this module and use them (`read_window`, `replace_text`, `excerpt`, `read_file`,
`change_file`; `shell_line` and `main` are the road in).
"""

import json
import mimetypes
import os
import shlex
import stat
import sys
import tempfile

ANSWER_BYTES = 16 * 1024       # one answer, at most
LINE_CHARS = 2000              # one line of a read, at most
SHOWN_LINE_CHARS = 500         # one line of what a change shows, at most
DEFAULT_LINES, MOST_LINES = 200, 400
AROUND = 3                     # lines shown on each side of a change
MAX_MATCHES_SAID = 5
MOST_FILE_BYTES = 32 << 20     # a bigger file is for a command
MOST_REQUEST_BYTES = 8 << 20
MOST_LISTED = 200
TOOLS = ("read_file", "change_file")


class Refused(Exception):
    """Not done, and why: the answer, in words for the model."""


# ── numbers ─────────────────────────────────────────────────────────────

def _int(value, default, name):
    if value is None or value == "":
        return default
    if isinstance(value, bool):
        raise Refused("%s must be a number" % name)
    try:
        return int(float(value))
    except (TypeError, ValueError):
        raise Refused("%s must be a number" % name)


def clamp_lines(value):
    return min(max(_int(value, DEFAULT_LINES, "lines"), 1), MOST_LINES)


def clamp_from(value):
    return max(_int(value, 1, "from_line"), 1)


# ── what a file is ──────────────────────────────────────────────────────

_MAGIC = ((b"\x89PNG", "a PNG image"), (b"\xff\xd8\xff", "a JPEG image"), (b"GIF8", "a GIF image"),
          (b"%PDF", "a PDF document"), (b"PK\x03\x04", "a zip archive"), (b"\x1f\x8b", "gzip data"),
          (b"\x7fELF", "an ELF program"), (b"SQLite format 3", "a SQLite database"))


def describe_binary(data, name=""):
    for magic, what in _MAGIC:
        if data.startswith(magic):
            return what
    kind = mimetypes.guess_type(name)[0] if name else None
    return "binary data" + (" (%s)" % kind if kind else "")


def decode(data):
    """The text of `data`, or None when it is not text (a NUL byte, or not UTF-8)."""
    if b"\x00" in data[:8192]:
        return None
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        return None


def is_crlf(text):
    """Every line ends CRLF: then the lines are worked on without the CR and written back with it."""
    return "\r\n" in text and text.count("\r\n") == text.count("\n")


def split_lines(text):
    lines = text.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    return lines


def _numbered(number, width, line, cap=SHOWN_LINE_CHARS):
    if len(line) > cap:
        line = line[:cap] + "… (line cut, %d more characters)" % (len(line) - cap)
    return "%*d\t%s" % (width, number, line)


# ── reading ─────────────────────────────────────────────────────────────

def read_window(data, from_line=1, lines=DEFAULT_LINES, name=""):
    """What `read_file` answers for a file's bytes: numbered lines, the file's count of lines and what is left."""
    text = decode(data)
    if text is None:
        return "%s is not text: %s, %d bytes. Use a command to look at it." % (name or "this file",
                                                                                describe_binary(data, name), len(data))
    crlf = is_crlf(text)
    rows = split_lines(text.replace("\r\n", "\n") if crlf else text)
    total = len(rows)
    first = clamp_from(from_line)
    count = clamp_lines(lines)
    head = "%s: %d line%s%s" % (name or "file", total, "" if total == 1 else "s", ", CRLF line endings" if crlf else "")
    if first > total:
        return head + "\n(from_line %d begins after the end.)" % first if total else head + "\n(empty)"
    width = max(4, len(str(min(total, first + count - 1))))
    out, used, last, cut = [], len(head.encode()) + 400, first - 1, False
    for number in range(first, min(total, first + count - 1) + 1):
        row = rows[number - 1]
        if len(row) > LINE_CHARS:
            row = row[:LINE_CHARS] + "… (line cut, %d more characters)" % (len(row) - LINE_CHARS)
        shown = "%*d\t%s" % (width, number, row)
        used += len(shown.encode()) + 1
        if used > ANSWER_BYTES and out:
            cut = True
            break
        out.append(shown)
        last = number
    foot = ""
    if cut:
        foot = "(cut at line %d: an answer holds at most 16 KiB; lines %d to %d are left; from_line=%d reads on.)" % (
            last + 1, last + 1, total, last + 1)
    elif last < total:
        foot = "(lines %d to %d are left; from_line=%d reads on.)" % (last + 1, total, last + 1)
    return "\n".join([head] + out + ([foot] if foot else []))


def _path(value):
    if not isinstance(value, str) or not value:
        raise Refused("path is needed")
    if "\x00" in value:
        raise Refused("path holds a NUL byte")
    return os.path.expanduser(value)


def list_folder(path):
    try:
        names = sorted(os.listdir(path))
    except OSError as e:
        raise Refused("cannot list %s: %s" % (path, e.strerror or e))
    rows = []
    for name in names[:MOST_LISTED]:
        rows.append(name + ("/" if os.path.isdir(os.path.join(path, name)) else ""))
    more = len(names) - len(rows)
    out = "%s is a folder with %d entr%s:\n%s" % (path, len(names), "y" if len(names) == 1 else "ies", "\n".join(rows))
    if more > 0:
        out += "\n(… %d more)" % more
    return out[:ANSWER_BYTES]


def read_bytes(path):
    try:
        info = os.stat(path)
    except OSError as e:
        raise Refused("cannot read %s: %s" % (path, e.strerror or e))
    if not stat.S_ISREG(info.st_mode):
        raise Refused("%s is not a regular file or folder" % path)
    if info.st_size > MOST_FILE_BYTES:
        raise Refused("%s is %d bytes, too big to read whole: use a command for part of it" % (path, info.st_size))
    try:
        with open(path, "rb") as fh:
            return fh.read()
    except OSError as e:
        raise Refused("cannot read %s: %s" % (path, e.strerror or e))


def read_file(path, from_line=1, lines=DEFAULT_LINES):
    path = _path(path)
    if os.path.isdir(path):
        return list_folder(path)
    return read_window(read_bytes(path), from_line, lines, name=path)


# ── changing ────────────────────────────────────────────────────────────

def match_lines(text, old):
    """The line (from 1) each non-overlapping match of `old` begins on."""
    found, at = [], 0
    while True:
        i = text.find(old, at)
        if i < 0:
            return found
        found.append(text.count("\n", 0, i) + 1)
        at = i + len(old)


def replace_text(text, old, new, every):
    """`text` with `old` replaced by `new`, and the lines the new text holds, as (first, last) in the new
    text (last is first - 1 when the new text is empty). Refuses unless exactly one match, or `every`."""
    if not isinstance(old, str) or old == "":
        raise Refused("old must be the text to replace, not empty")
    if not isinstance(new, str):
        raise Refused("new must be text")
    if old == new:
        raise Refused("old and new are the same: nothing to change")
    lines = match_lines(text, old)
    if not lines:
        raise Refused("old is not in the file: 0 matches. Read the file again; the text must be the same, spaces and line ends too.")
    if len(lines) > 1 and not every:
        said = ", ".join(str(n) for n in lines[:MAX_MATCHES_SAID])
        raise Refused("old is in the file %d matches, so it is not clear which: lines %s%s. Add more of the surrounding text "
                      "to old, or pass all=true to change every one." % (
                          len(lines), said, " and more" if len(lines) > MAX_MATCHES_SAID else ""))
    out, spans, at, delta = [], [], 0, 0
    grown = new.count("\n")
    for line in lines:
        i = text.find(old, at)
        out.append(text[at:i])
        out.append(new)
        first = text.count("\n", 0, i) + 1 + delta
        spans.append((first, first + grown))
        delta += grown - old.count("\n")
        at = i + len(old)
    out.append(text[at:])
    result = "".join(out)
    if not new:
        spans = [(a, a - 1) for a, _ in spans]
    return result, spans


def excerpt(text, spans, around=AROUND):
    """The changed lines with `around` lines each side, numbered, near hunks as one, within the answer's size."""
    rows = split_lines(text)
    total = len(rows)
    ranges = []
    for a, b in sorted(spans):
        lo, hi = max(1, a - around), min(total, max(b, a - 1) + around)
        if ranges and lo <= ranges[-1][1] + 1:
            ranges[-1][1] = max(ranges[-1][1], hi)
        else:
            ranges.append([lo, hi])
    width = max(4, len(str(total)))
    out, used = [], 0
    for n, (lo, hi) in enumerate(ranges):
        if n:
            out.append("   …")
        for number in range(lo, hi + 1):
            shown = _numbered(number, width, rows[number - 1])
            used += len(shown.encode()) + 1
            if used > ANSWER_BYTES - 600:
                out.append("(… the rest of what changed is not shown)")
                return "\n".join(out)
            out.append(shown)
    return "\n".join(out)


def can_write(path):
    """Whether this process may write at `path`: the file when it is there, else the nearest folder that is."""
    here = path
    while True:
        if os.path.lexists(here):
            return os.access(here, os.W_OK | (os.X_OK if os.path.isdir(here) else 0))
        parent = os.path.dirname(here)
        if parent == here:
            return False
        here = parent


def write_atomic(target, data, mode):
    """`data` at `target`: written beside it, then renamed over it, so a stop leaves the old file whole."""
    folder = os.path.dirname(target) or "."
    try:
        os.makedirs(folder, exist_ok=True)
        fd, temp = tempfile.mkstemp(prefix=".yos-", suffix=".tmp", dir=folder)
    except OSError as e:
        raise Refused("cannot write in %s: %s" % (folder, e.strerror or e))
    try:
        try:
            with os.fdopen(fd, "wb") as fh:
                fh.write(data)
                fh.flush()
                os.fsync(fh.fileno())
            os.chmod(temp, mode)
        except OSError as e:
            raise Refused("cannot write %s: %s" % (target, e.strerror or e))
        os.replace(temp, target)
    finally:
        if os.path.lexists(temp):
            try:
                os.unlink(temp)
            except OSError:
                pass


def _umask():
    mask = os.umask(0)
    os.umask(mask)
    return mask


def change_file(path, old=None, new=None, content=None, all=False):
    path = _path(path)
    by_text = old is not None or new is not None
    if by_text == (content is not None):
        raise Refused("give either old and new, or content: not both and not neither")
    if by_text and (old is None or new is None):
        raise Refused("old and new go together")
    if content is not None and not isinstance(content, str):
        raise Refused("content must be text")
    target = os.path.realpath(path)      # a link is followed, to a place a command could write
    if os.path.isdir(target):
        raise Refused("%s is a folder" % path)
    if not can_write(target):
        raise Refused("%s cannot be written from here" % target)
    exists = os.path.exists(target)
    if exists and not os.path.isfile(target):
        raise Refused("%s is not a regular file" % path)
    mode = stat.S_IMODE(os.stat(target).st_mode) if exists else 0o666 & ~_umask()
    crlf, before = False, None
    if exists:
        before = read_bytes(target)
        existing = decode(before)
        if existing is None:
            raise Refused("%s is not text (%s): use a command" % (path, describe_binary(before, path)))
        crlf = is_crlf(existing)
    elif by_text:
        raise Refused("%s is not there: give content to make it" % path)
    if by_text:
        text = existing.replace("\r\n", "\n") if crlf else existing
        if crlf:
            old, new = old.replace("\r\n", "\n"), new.replace("\r\n", "\n")
        result, spans = replace_text(text, old, new, all is True)
        said = "changed %s: %d place%s" % (path, len(spans), "" if len(spans) == 1 else "s")
    else:
        result = content.replace("\r\n", "\n") if crlf else content
        rows = split_lines(result)
        spans = [(1, len(rows))] if rows else []
        said = "%s %s: %d line%s" % ("replaced" if exists else "made", path, len(rows), "" if len(rows) == 1 else "s")
    data = (result.replace("\n", "\r\n") if crlf else result).encode("utf-8")
    write_atomic(target, data, mode)
    shown = excerpt(result, spans) if spans else ""
    return said + (", CRLF line endings kept" if crlf else "") + ("\n" + shown if shown else "")


# ── the road in ─────────────────────────────────────────────────────────

def shell_line(helper, tool, args):
    """The one command line a call becomes: this program, with the request on its standard input as a
    single line of JSON in a quoted here-document. Nothing of the request is ever read by the shell;
    the line shows the person the tool, the path and the change as they are."""
    body = json.dumps({"tool": tool, "args": args}, ensure_ascii=False, separators=(", ", ": "))
    tag = "YOS_EOF"
    while tag in body:
        tag += "_X"
    return "python3 -I %s <<'%s'\n%s\n%s" % (shlex.quote(helper), tag, body, tag)


def run(request):
    """One request (the parsed JSON) to its answer. Refused on anything it does not know."""
    if not isinstance(request, dict) or request.get("tool") not in TOOLS or not isinstance(request.get("args"), dict):
        raise Refused("not a request this program takes")
    args = request["args"]
    if request["tool"] == "read_file":
        return read_file(args.get("path"), args.get("from_line"), args.get("lines"))
    return change_file(args.get("path"), args.get("old"), args.get("new"), args.get("content"), args.get("all"))


def main(stdin=None, stdout=None):
    stdin, stdout = stdin or sys.stdin, stdout or sys.stdout
    try:
        raw = stdin.read(MOST_REQUEST_BYTES + 1)
        if len(raw) > MOST_REQUEST_BYTES:
            raise Refused("the request is too big")
        try:
            request = json.loads(raw)
        except ValueError:
            raise Refused("the request is not JSON")
        answer = run(request)
    except Refused as e:
        stdout.write("refused: %s\n" % e)
        return 1
    stdout.write(answer + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
