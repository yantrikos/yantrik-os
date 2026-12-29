"""The shape of a call, in text (#2097): JSON objects in a text, which of them are calls of this turn's tools, and what each one means."""

from __future__ import annotations

import json
import re
from typing import Any, Iterable, List, Optional, Set, Tuple

_DECODER = json.JSONDecoder(strict=False)       # as yos-mcp reads it: a model at home puts real line breaks into a text
_APP, _ACTION = re.compile(r'"app"\s*:\s*"([^"]*)"'), re.compile(r'"action"\s*:\s*"([^"]*)"')
_NAME = re.compile(r'"name"\s*:\s*"([^"]*)"')
MOST_LEVELS = 3


def blocks(content: str) -> Tuple[List[Any], Optional[int]]:
    """Each JSON object in the text, as (start, end, value), left to right, none inside another; and where the first one that does not end
    begins (a reply cut off halfway), or None."""
    found, at, broken = [], 0, None
    while True:
        at = content.find("{", at)
        if at < 0:
            return found, broken
        try:
            value, end = _DECODER.raw_decode(content, at)
        except (ValueError, RecursionError):
            broken = at if broken is None else broken
            at += 1
            continue
        found.append((at, end, value))
        at = end


def whole_at(text: str) -> Optional[int]:
    """Where the JSON object that the text begins with ends, or None when it does not begin with a whole one: the text is read once."""
    if not text.startswith("{"):
        return None
    try:
        return _DECODER.raw_decode(text, 0)[1]
    except (ValueError, RecursionError):
        return None


def shaped(value: Any, names: Set[str]) -> bool:
    """The shape of a call of this turn's own tools: `app` and `action` as `os_act` takes them, or `name` and `arguments` of a tool of the list."""
    if not isinstance(value, dict):
        return False
    if "os_act" in names and isinstance(value.get("app"), str) and isinstance(value.get("action"), str):
        return True
    return isinstance(value.get("name"), str) and value["name"] in names and "arguments" in value


def meaning(value: Any) -> Tuple[str, str]:
    """What a block of that shape calls: ("app", "action"), or (tool, "") for a call of any other tool."""
    if isinstance(value.get("app"), str) and isinstance(value.get("action"), str):
        return value["app"], value["action"]
    inner = value.get("arguments")
    if isinstance(inner, str):
        try:
            inner = json.loads(inner, strict=False)
        except (ValueError, RecursionError):
            inner = None
    if value["name"] == "os_act" and isinstance(inner, dict) and isinstance(inner.get("app"), str) and isinstance(inner.get("action"), str):
        return inner["app"], inner["action"]
    return value["name"], ""


def cut_off(tail: str) -> Optional[Tuple[str, str]]:
    """What a block that never ends says it calls, when it holds the keys of a call; else None."""
    app, action, name = _APP.search(tail), _ACTION.search(tail), _NAME.search(tail)
    if app and action:
        return app.group(1), action.group(1)
    if name and '"arguments"' in tail:
        return name.group(1), ""
    return None


def unescaped(text: str) -> List[str]:
    """The text, and as it reads inside a JSON string, one level and two: an app answers in JSON, and what a page said arrives with its quotes escaped."""
    out = [text]
    for _ in range(2):
        out.append(out[-1].replace('\\"', '"').replace("\\n", "\n").replace("\\t", "\t").replace("\\\\", "\\"))
    return out


def meant_in(text: str, names: Iterable[str], levels: int = 0) -> Set[Tuple[str, str]]:
    """What every block of the shape of a call in this text means, in any of its readings, and inside the strings of the blocks as well."""
    names, out = set(names), set()
    for reading in unescaped(text):
        _walk(blocks(reading)[0], names, out, levels)
    return out


def _walk(found: List[Any], names: Set[str], out: Set[Tuple[str, str]], levels: int) -> None:
    for _, _, value in found:
        stack = [value]
        while stack:
            here = stack.pop()
            if isinstance(here, dict):
                if shaped(here, names):
                    out.add(meaning(here))
                stack.extend(here.values())
            elif isinstance(here, list):
                stack.extend(here)
            elif isinstance(here, str) and levels < MOST_LEVELS and "{" in here:
                out |= meant_in(here, names, levels + 1)
