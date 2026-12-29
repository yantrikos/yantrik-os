"""What fired in the loop in one turn, as one line for the journal (#2128, point 3).

Names and numbers only: never a word of what was said, of a file name or of a tool's arguments. A name that does not look like one of
ours (`[a-z0-9_.]`, short) is written as `other`, so a text that found its way into a name still cannot get into the journal.

    turn: steps=3 retries=0 trims=1 gists=1 pushes=said_not_done circles=- free_looks=0 groups=web closing=no(still_to_do)
          call_as_text=0 memory=there thinking_s=2.4 writing_s=0.9 end=done
"""

from __future__ import annotations

import re
import time
from typing import Any, Dict, List

_NAME = re.compile(r"[a-z0-9_.]{1,40}\Z")
COUNTS = ("steps", "retries", "trims", "gists", "free_looks", "call_as_text")
LISTS = ("pushes", "circles", "groups")


def name(word: Any) -> str:
    word = str(word)
    return word if _NAME.match(word) else "other"


class Span:
    """The time between the first and the last piece of one kind in one reply: the seconds it thought, or wrote."""

    def __init__(self) -> None:
        self._at: Dict[str, List[float]] = {}

    def tick(self, kind: str) -> None:
        now = time.monotonic()
        self._at.setdefault(kind, [now, now])[1] = now

    def seconds(self, kind: str) -> float:
        first, last = self._at.get(kind, (0.0, 0.0))
        return last - first


class Tally:
    def __init__(self) -> None:
        self.counts: Dict[str, int] = {key: 0 for key in COUNTS}
        self.lists: Dict[str, List[str]] = {key: [] for key in LISTS}
        self.said: Dict[str, str] = {"closing": "off", "memory": "unknown"}
        self.thinking = self.writing = 0.0
        self.end = "done"

    def add(self, key: str, n: int = 1) -> None:
        self.counts[key] = self.counts.get(key, 0) + n

    def note(self, key: str, word: Any) -> None:
        """One more name under `pushes`, `circles` or `groups`, once."""
        word = name(word)
        if word not in self.lists[key]:
            self.lists[key].append(word)

    def say(self, key: str, word: Any) -> None:
        """The last word under `closing` or `memory`: a name, or `name(reason)`."""
        text = str(word)
        self.said[key] = text if re.fullmatch(r"[a-z0-9_.]{1,40}(\([a-z0-9_.]{1,40}\))?", text) else "other"

    def timed(self, span: Span) -> None:
        self.thinking += span.seconds("think")
        self.writing += span.seconds("write")

    def line(self) -> str:
        parts = ["steps=%d" % self.counts["steps"], "retries=%d" % self.counts["retries"],
                 "trims=%d" % self.counts["trims"], "gists=%d" % self.counts["gists"]]
        parts.append("pushes=" + (",".join(self.lists["pushes"]) or "-"))
        parts.append("circles=" + (",".join(self.lists["circles"]) or "-"))
        parts.append("free_looks=%d" % self.counts["free_looks"])
        parts.append("groups=" + (",".join(self.lists["groups"]) or "-"))
        parts.append("closing=" + self.said["closing"])
        parts.append("call_as_text=%d" % self.counts["call_as_text"])
        parts.append("memory=" + self.said["memory"])
        parts.append("thinking_s=%.1f writing_s=%.1f" % (self.thinking, self.writing))
        parts.append("end=" + name(self.end))
        return "turn: " + " ".join(parts)
