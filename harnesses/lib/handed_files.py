"""Files the person handed over with a message (#2128): told to the model as data, in front of their words.

The desktop sends `options.attachments` (`Turn.attachments`). Only a name or path and a size are said, as one line marked as the
desktop's; nothing is opened, and no content (`content_b64`) is ever put in front of the model: opening goes through the
normal tools, marks and cards. A name is somebody's text: no control or direction sign, no square bracket, bounded.
"""

from __future__ import annotations

import re
import unicodedata
from typing import Any, Dict, List

DESK = "[from the desktop, not the person]"
HEAD = DESK + " The person handed over: "
# What the line becomes in the turns after: the model still knows what the chat was about, and is never told it was handed over again.
BEFORE = DESK + " With the message below, the person had handed over: "
MOST_FILES = 10
NAME_CHARS = 160
_BRACKETS = str.maketrans({"[": "(", "]": ")"})


def _clean(text: Any) -> str:
    line = unicodedata.normalize("NFKC", str(text))
    line = " ".join("".join(c if c.isprintable() else " " for c in line).split())
    line = line.translate(_BRACKETS)
    return line if len(line) <= NAME_CHARS else line[:NAME_CHARS].rstrip() + "…"


def _size(size: Any) -> str:
    if isinstance(size, bool) or not isinstance(size, (int, float)) or size < 0:
        return ""
    for unit, step in (("GB", 10 ** 9), ("MB", 10 ** 6), ("kB", 10 ** 3)):
        if size >= step:
            return " (%s %s)" % (("%.1f" % (size / step)).rstrip("0").rstrip("."), unit)
    return " (%d bytes)" % size


def line(files: List[Dict[str, Any]]) -> str:
    """The one line, or "" when no file with a name or a path was handed over."""
    named = []
    for f in files:
        where = _clean(f.get("path") or f.get("name") or "") if isinstance(f, dict) else ""
        if where:
            named.append(where + _size(f.get("size")))
    if not named:
        return ""
    shown, more = named[:MOST_FILES], len(named) - MOST_FILES
    return HEAD + ", ".join(shown) + (", and %d more" % more if more > 0 else "") + "."


def before(turn: Any, text: str) -> str:
    """`text` with the line in front of it, or `text` alone."""
    told = line(turn.attachments)
    return "%s\n\n%s" % (told, text) if told else text


def settle(messages: List[Dict[str, Any]]) -> None:
    """After a turn: the line of an earlier message says it was handed over then, so that no later turn reads it as handed over again."""
    for message in messages:
        content = message.get("content")
        if message.get("role") == "user" and isinstance(content, str) and content.startswith(HEAD):
            message["content"] = BEFORE + content[len(HEAD):]
