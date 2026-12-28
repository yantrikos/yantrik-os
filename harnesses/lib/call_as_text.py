"""A call that the model wrote as text (#2097): the rules.

A weak model answers "make a note and book a haircut" with two JSON blocks, `"app": "notes", "action": "new_note", ...`, and stops. The person
saw code and nothing was done. Here is what the loop of the Mind and DeepSeek (`plain_loop`) asks of these rules: whether a reply is such a
call (`find`), how a reply that begins like code is held back until that is clear (`Hold`), and what the person is told when the model does it
again (`Written`). Rules over words, no model in them. Nothing that stands in a text is ever run: a page or a mail can put it there."""

from __future__ import annotations

import re
import time
from datetime import datetime
from typing import Callable, Iterable, List, Optional

import call_quoted
import call_shapes
import closing
import closing_lines

ASK = "[from the desktop, not the person] You wrote the call as text. Nothing was run. Make it as a tool call."
NOTHING_DONE = ("The model wrote down what it meant to do instead of doing it. Nothing was done. Ask again, or pick another model.")
SOME_DONE = "The model wrote down what it meant to do instead of doing it. %s The rest was not done. Ask again for the rest, or pick another model."
CHECK = "The model wrote down what it meant to do instead of doing it. Check what was done before you ask again."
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
# Where code begins, and the end of a piece that may still become such a beginning. Read from the second sign on: the first is what
# stood before.
_BEGINS = re.compile(r"```|(?<=\n)[ \t]*\{")
_MAY_BEGIN = re.compile(r"(?:(?<=\n)[ \t]+|`{1,2}|)$")
_FENCE = re.compile(r"```[a-z]*", re.I)


def asked_for(request: str) -> bool:
    """Whether the person asked for JSON, an example or how a call is made: they are to be given it."""
    return bool(_ASKED_FOR_IT.search(request))


def find(content: str, names: Iterable[str], request: str = "", seen: Callable[[], call_quoted.Seen] = lambda: call_quoted.Seen([], [], [])) -> bool:
    """Whether this reply, which has no tool call, is a call written as text, whole or cut off halfway. Not when the person asked for JSON or
    for how to call something; not a block that the chat holds (a page, a mail, a note, the person's own words), which is a quotation and
    not the model's; not an answer of some length that holds a block among its words (a note, an explanation)."""
    if "{" not in content or asked_for(request):
        return False
    names = set(names)
    found, broken = call_shapes.blocks(content)
    calls = [(start, end, call_shapes.meaning(value)) for start, end, value in found if call_shapes.shaped(value, names)]
    if broken is not None and not any(start <= broken < end for start, end, _ in found):
        half = call_shapes.cut_off(content[broken:])
        if half:
            calls.append((broken, len(content), half))
    if not calls:
        return False
    around, last = [], 0
    for start, end, _ in sorted(calls):
        around.append(content[last:start])
        last = max(last, end)
    around.append(content[last:])
    if len(_FENCE.sub("", "".join(around)).strip()) > MOST_AROUND:
        return False
    here = seen()
    return any(not call_quoted.quoted(meant, here, names) for _, _, meant in calls)


class Hold:
    """What of a reply may be shown while it is still being written. Words are shown as they come. Where code begins, with a fence or `{`, at
    the start or after a sentence, the rest is held until it is clear what it is: when the block is whole and no call, or at 200 characters
    or half a second. A call, and a block that has already shown the keys of one by then, is held to the end of the reply; anything else is
    shown at once."""

    def __init__(self, looks: Callable[[str], bool], clock: Callable[[], float] = time.monotonic, asked: bool = False) -> None:
        self._looks, self._clock = looks, clock
        self._held, self._began = "", None
        self._before = "\n"         # the last sign shown; a new line at the start
        self._state = "open" if asked else "words"   # words, holding, to_end, open; a person who asked for JSON is given it as it comes

    def feed(self, piece: str) -> str:
        """What may be shown now, of the piece and of what was held before it. A piece of several lines is read line by line, so that it
        makes no difference how a reply is cut."""
        return "".join(self._line(line) for line in piece.splitlines(keepends=True))

    def _line(self, piece: str) -> str:
        if self._state == "open":
            return piece
        self._held += piece
        shown = ""
        if self._state == "words":
            whole = self._before + self._held
            begins = _BEGINS.search(whole, 1)
            at = (begins or _MAY_BEGIN.search(whole, 1)).start()
            shown, self._held, self._before = whole[1:at], whole[at:], whole[at - 1]
            if not begins:
                return shown
            self._began, self._state = self._clock(), "holding"
        return shown + self._held_back()

    def _held_back(self) -> str:
        if self._state == "to_end":
            return ""
        if self._looks(self._held) or _KEYS.search(self._held):
            self._state = "to_end"
            return ""
        if self._whole(self._held.lstrip()):
            return self._show("words")           # an example; another block may follow it
        if len(self._held) > HOLD_CHARS or self._clock() - self._began > HOLD_SECONDS:
            return self._show("open")
        return ""

    @staticmethod
    def _whole(start: str) -> bool:
        """The first block is complete, and it is no call."""
        if start.startswith("```"):
            return "```" in start[3:]
        found = call_shapes.blocks(start)[0]
        return bool(found) and found[0][0] == 0

    def _show(self, state: str) -> str:
        out, self._held, self._state, self._before = self._held, "", state, self._held[-1]
        return out

    def end(self, content: str) -> str:
        """What is left to show when the reply is over: what was held, unless the whole of it is a call."""
        held, self._held, self._state = self._held, "", "open"
        return "" if held and self._looks(content) else held


class Written:
    """What a turn did before the model wrote a call as text, and whether it was asked once already."""

    def __init__(self) -> None:
        self.asked = False
        self.mine: List[dict] = []          # the messages of the chat that hold the code, and the desktop's word about it
        self._lines: List[str] = []
        self._others = False
        self._made = 0

    def note(self, calls: List[dict], told: dict, now: Optional[datetime] = None) -> None:
        """The acts of this step that were done, in the words of `closing_lines`."""
        now = now or datetime.now()
        self._made += len(calls)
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

    def forget(self, messages: List[dict]) -> None:
        """The chat without the code that the model wrote and without the desktop's word about it: the next turn must not repeat it."""
        messages[:] = [m for m in messages if not any(m is mine for mine in self.mine)]

    def sentence(self) -> str:
        if not self._lines and not self._others:
            return CHECK if self._made else NOTHING_DONE
        return SOME_DONE % " ".join(self._lines + ([OTHERS] if self._others else []))
