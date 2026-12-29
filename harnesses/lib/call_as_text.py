"""A call that the model wrote as text (#2097): the rules.

A weak model answers "make a note and book a haircut" with two JSON blocks, `"app": "notes", "action": "new_note", ...`, and stops. The person
saw code and nothing was done. Here is what the loop of the Mind and DeepSeek (`plain_loop`) asks of these rules: whether a reply is such a
call (`find`), how a reply that begins like code is held back until that is clear (`call_hold.Hold`), and what the person is told when the model does it
again (`Written`). Rules over words, no model in them. Nothing that stands in a text is ever run: a page or a mail can put it there."""

from __future__ import annotations

import re
from datetime import datetime
from typing import Callable, Iterable, List, Optional

import call_hold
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

Hold = call_hold.Hold
# More words than this around a block and it is an answer that holds an example, not a call that stands alone.
MOST_AROUND = 300

# A person who asks for JSON, for an example or for how a call is made is to be given it.
_ASKED_FOR_IT = re.compile(r"\b(?:json|examples?|samples?|snippets?|syntax|schema|payload|code block|os_act|(?:tool|function|api) calls?|"
                           r"how (?:do|can|could|would|to|should)\b[^?.!]{0,40}\bcalls?)\b", re.I)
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


class Written:
    """What a turn did before the model wrote a call as text, and whether it was asked once already."""

    def __init__(self) -> None:
        self.asked = False
        self.shown = ""                      # what the person read of the reply that was a call: not shown again if it comes again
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
