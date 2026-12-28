"""A call that the model wrote as text (#2097): the rules.

A weak model answers "make a note and book a haircut" with two JSON blocks, `"app": "notes", "action": "new_note", ...`, and stops. The person
saw code and nothing was done. Here is what the loop of the Mind and DeepSeek (`plain_loop`) asks of these rules: whether a reply is such a
call (`find`), how a reply that begins like code is held back until that is clear (`Hold`), and what the person is told when the model does it
again (`Written`). Rules over words, no model in them. Nothing that stands in a text is ever run: a page or a mail can put it there."""

from __future__ import annotations

import json
import re
import time
from datetime import datetime
from typing import Any, Callable, Iterable, List, Optional, Set

import closing
import closing_lines

ASK = "[from the desktop, not the person] You wrote the call as text. Nothing was run. Make it as a tool call."
NOTHING_DONE = ("The model wrote down what it meant to do instead of doing it. Nothing was done. Ask again, or pick another model.")
SOME_DONE = "The model wrote down what it meant to do instead of doing it. %s The rest was not done. Ask again for the rest, or pick another model."
OTHERS = "Other steps before it are listed above."
LOG = "call as text"

HOLD_CHARS = 200
HOLD_SECONDS = 0.5
# More words than this around a block and it is an answer that holds an example, not a call that stands alone.
MOST_AROUND = 300

# A person who asks for JSON, for an example or for how a call is made is to be given it.
_ASKED_FOR_IT = re.compile(r"\b(?:json|examples?|samples?|snippets?|syntax|schema|payload|code block|os_act|(?:tool|function|api) calls?|"
                           r"how (?:do|can|could|would|to|should)\b[^?.!]{0,40}\bcalls?)\b", re.I)
_KEYS = re.compile(r"\"(?:action|app|arguments)\"\s*:")
_FENCE = re.compile(r"```[a-z]*", re.I)


def _compact(text: str) -> str:
    return re.sub(r"\s+", "", text)


def _blocks(content: str) -> List[Any]:
    """Each JSON object in the text, as (start, end, value), left to right, none inside another."""
    found, at, decoder = [], 0, json.JSONDecoder()
    while True:
        at = content.find("{", at)
        if at < 0:
            return found
        try:
            value, end = decoder.raw_decode(content, at)
        except (ValueError, RecursionError):
            at += 1
            continue
        found.append((at, end, value))
        at = end


def _shaped(value: Any, names: Set[str]) -> bool:
    """The shape of a call of this turn's own tools: `app` and `action` as `os_act` takes them, or `name` and `arguments` of a tool of the list."""
    if not isinstance(value, dict):
        return False
    if "os_act" in names and isinstance(value.get("app"), str) and isinstance(value.get("action"), str):
        return True
    return isinstance(value.get("name"), str) and value["name"] in names and "arguments" in value


def find(content: str, names: Iterable[str], request: str = "", seen: Callable[[], str] = lambda: "") -> bool:
    """Whether this reply, which has no tool call, is a call written as text. Not when the person asked for JSON or for how to call
    something; not a block that a page, a mail or a result of this turn holds, which is theirs and not the model's; not an answer of some
    length that holds a block among its words (a note, an explanation)."""
    if "{" not in content or _ASKED_FOR_IT.search(request):
        return False
    names = set(names)
    calls = [b for b in _blocks(content) if _shaped(b[2], names)]
    if not calls:
        return False
    around, last = [], 0
    for start, end, _ in calls:
        around.append(content[last:start])
        last = end
    around.append(content[last:])
    if len(_FENCE.sub("", "".join(around)).strip()) > MOST_AROUND:
        return False
    there = _compact(seen()) if seen else ""
    return any(_compact(content[start:end]) not in there for start, end, _ in calls)


class Hold:
    """What of a reply may be shown while it is still being written. A reply that begins with a code fence or `{` is held until it is clear
    what it is: when its first block is whole and no call, or at 200 characters or half a second. A call, and a reply that has already
    shown the keys of one by then, is held to its end; anything else is shown at once, with what was held."""

    def __init__(self, looks: Callable[[str], bool], clock: Callable[[], float] = time.monotonic) -> None:
        self._looks, self._clock = looks, clock
        self._held, self._began = "", None
        self._state = "new"     # new, holding, to_end, open

    def feed(self, piece: str) -> str:
        """The piece, with what was held before it, when they may be shown now; "" when they are held."""
        if self._state == "open":
            return piece
        if self._state == "new":
            self._began = self._clock()
            self._state = "holding"
        self._held += piece
        start = self._held.lstrip()
        if start and not start.startswith(("```", "{")):
            return self._open()
        if self._state == "to_end" or not start:
            return ""
        if self._looks(self._held) or _KEYS.search(self._held):
            self._state = "to_end"
            return ""
        if len(self._held) > HOLD_CHARS or self._clock() - self._began > HOLD_SECONDS or self._whole(start):
            return self._open()
        return ""

    @staticmethod
    def _whole(start: str) -> bool:
        """The first block is complete, and it is no call."""
        if start.startswith("```"):
            return "```" in start[3:]
        found = _blocks(start)
        return bool(found) and found[0][0] == 0

    def _open(self) -> str:
        out, self._held, self._state = self._held, "", "open"
        return out

    def end(self, content: str) -> str:
        """What is left to show when the reply is over: what was held, unless the whole of it is a call."""
        held, self._held, self._state = self._held, "", "open"
        return "" if held and self._looks(content) else held


class Written:
    """What a turn did before the model wrote a call as text, and whether it was asked once already."""

    def __init__(self) -> None:
        self.asked = False
        self._lines: List[str] = []
        self._others = False

    def note(self, calls: List[dict], told: dict, now: Optional[datetime] = None) -> None:
        """The acts of this step that were done, in the words of `closing_lines`."""
        now = now or datetime.now()
        for call in calls:
            act = closing._act_of(call)
            answer = told.get(call["id"], "")
            if act is None or not closing._done(answer):
                continue
            listed = closing_lines.ACTS.get(act[:2])
            line = listed.line(act[2], closing_lines.body_of(answer), now) if listed else ""
            if not line:
                self._others = True
            elif line not in self._lines:
                self._lines.append(line)

    def sentence(self) -> str:
        if not self._lines and not self._others:
            return NOTHING_DONE
        return SOME_DONE % " ".join(self._lines + ([OTHERS] if self._others else []))
