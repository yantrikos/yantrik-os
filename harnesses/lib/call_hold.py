"""What of a reply may be shown while it is still being written (#2097): a reply that holds a call is kept back until it is clear what it is.

Words are shown as they come. Where code begins, a fence or a `{` and then a `"` (anywhere, also on a line of words, in a list, in `[...]`,
in backticks or in `<tool_call>`), it is held. A block that opens a JSON object is held until it is whole and no call, or until it is far
too long to be one (a slow model must not beat a clock); other code is let go at 200 signs or half a second. A call, and a block that has
shown the keys of one, is held to the end of the reply."""

from __future__ import annotations

import re
import time
from typing import Callable

import call_shapes

HOLD_CHARS = 200
HOLD_SECONDS = 0.5
OPEN_CHARS = 4_000          # a block that opens a JSON object is held at most so long
SPACES = 20                 # the most that is kept back for what may follow a `{`

_KEYS = re.compile(r"\"(?:action|app|arguments)\"\s*:")
_SIGN = r"(?:<tool_call>|\[|`)"
_BEGINS = re.compile(r"```|(?:%s\s{0,%d})?\{\s{0,%d}\"" % (_SIGN, SPACES, SPACES))
_TAG = "<tool_call>"
_MAY_BEGIN = re.compile(r"(?:(?:%s|%s|`{1,2})\s{0,%d})?(?:\{\s{0,%d})?$" % (
    "|".join(re.escape(_TAG[:n]) for n in range(len(_TAG), 0, -1)), r"\[", SPACES, SPACES))
_SIGNS_BEFORE = re.compile(r"^(?:<tool_call>|\[|`(?!``))?\s*")
_OPENS = re.compile(r"^(?:```(?:json)?\s*(?:\{\s*(?:\"|$)|$)|\{\s*\")", re.I)
_FENCE = "```"
_WINDOW = 80                # more than the longest thing that may be kept back at the end of a piece


class Hold:
    def __init__(self, looks: Callable[[str], bool], clock: Callable[[], float] = time.monotonic, asked: bool = False,
                 shown_before: str = "") -> None:
        self._looks, self._clock = looks, clock
        self._held, self._began = "", 0.0
        self._tail = ""                       # inside a fence that was let go: the last signs of it
        self._owed = shown_before.strip()     # what the person read already this turn; not shown again
        self._pending = ""
        self._said: list = []
        self._state = "open" if asked else "words"   # words, holding, to_end, skipping, open

    @property
    def shown(self) -> str:
        """All that was shown of the reply."""
        return "".join(self._said)

    def feed(self, piece: str) -> str:
        """What may be shown now, of the piece and of what was held before it."""
        out, rest = [], piece
        while rest:
            shown, rest = self._step(rest)
            out.append(shown)
        return self._new("".join(out))

    def _new(self, text: str) -> str:
        """What is shown, less the sentence that the person read already on the try before: it is held back while it is being repeated."""
        if self._owed:
            self._pending += text
            probe = self._pending.lstrip()
            if self._owed.startswith(probe):
                return ""                                  # still the same words, or nothing yet
            text, self._pending = self._pending, ""
            text = self._less_owed(text)
            self._owed = ""
        if text:
            self._said.append(text)
        return text

    def _less_owed(self, text: str, owed: str = "") -> str:
        """The text without the sentence of the try before at its start, when that sentence ends where a word ends ("OK" is not the start of "OKAY")."""
        owed, bare = owed or self._owed, text.lstrip()
        if not bare.startswith(owed):
            return text
        rest = bare[len(owed):]
        return rest if not owed[-1:].isalnum() or not rest[:1].isalnum() else text

    def _step(self, text: str):
        if self._state == "open":
            return text, ""
        if self._state == "skipping":
            both = self._tail + text
            at = both.find(_FENCE)
            if at < 0:
                self._tail = both[-2:]
                return text, ""
            self._state = "words"
            cut = at + 3 - len(self._tail)
            return text[:cut], text[cut:]
        self._held += text
        if self._state == "words":
            begins = _BEGINS.search(self._held)
            if begins:
                at = begins.start()
            else:
                at = _MAY_BEGIN.search(self._held, max(0, len(self._held) - _WINDOW)).start()
            shown, self._held = self._held[:at], self._held[at:]
            if not begins:
                return shown, ""
            self._began, self._state = self._clock(), "holding"
            more = self._decide()
            return shown + more[0], more[1]
        if self._state == "to_end":
            return "", ""
        return self._decide()

    def _decide(self):
        held = self._held
        lead = _SIGNS_BEFORE.match(held).end()
        end = self._whole(held[lead:])
        first = held if end is None else held[:lead + end]      # the first block alone: what comes after it is for later
        if self._looks(first) or _KEYS.search(first):
            self._state = "to_end"
            return "", ""
        if end is not None:
            self._held, self._state = "", "words"
            return first, held[lead + end:]
        opens = bool(_OPENS.match(held[lead:]))
        if len(held) > (OPEN_CHARS if opens else HOLD_CHARS) or (not opens and self._clock() - self._began > HOLD_SECONDS):
            self._held = ""
            if held.startswith(_FENCE):
                self._state, self._tail = "skipping", held[3:][-2:]
            else:
                self._state = "open"
            return held, ""
        return "", ""

    @staticmethod
    def _whole(start: str):
        """Where the first block ends, when it is whole and it is no call."""
        if start.startswith(_FENCE):
            at = start.find(_FENCE, 3)
            return at + 3 if at >= 0 else None
        return call_shapes.whole_at(start)

    def end(self, content: str) -> str:
        """What is left to show when the reply is over: what was held, unless the whole of it is a call."""
        held, self._held, self._state = self._held, "", "open"
        last = self._new("" if held and self._looks(content) else held)
        left, owed, self._owed, self._pending = self._pending, self._owed, "", ""
        if owed:
            left = self._less_owed(left, owed)
        if left:
            self._said.append(left)
        return last + left
