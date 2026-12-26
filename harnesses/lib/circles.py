"""Is a mind going round in circles? (#1956)

A fixed number of steps cannot tell: of the forty longest runs of the coding bench nearly every step up to the limit was a new
one, and the limit cut them off in their work. What tells is that nothing new comes: each call was made before in this turn,
and each brought what it had brought then. Over 468 recorded runs no one that came to a good end had two such steps in a row.
"""

from __future__ import annotations

import re
from typing import Sequence, Set, Tuple

SAY_AT = 4              # such steps in a row, and it is told
END_AT = 10             # and the turn ends
WAITED = 5.0            # seconds: a step that took this long may be waiting for something, and then the same is no circle
TOLD = "[from the desktop, not the person] You are going round in circles: "
GOES_ROUND = (TOLD + "your last %d steps made calls you had made before, and brought the same answers. If that is meant, go on. If not, take "
              "another way, or end and say what is done and what stands in the way.")
ENDS = ("(stopped: the last %d steps only repeated what was done before and brought nothing new. What was done until then stays. "
        "Tell me what to do differently, or ask for a smaller part.)")
_TIMES = re.compile(r"\b\d+(?:\.\d+)?\s*(?:ms|m|min|s|sec|seconds)\b", re.I)
_RUNS_ON = re.compile(r"\bstill running\b", re.I)


class Circles:
    """The calls of one turn with what they brought. Kept as hashes: the texts leave the history, and this does not follow them."""

    def __init__(self) -> None:
        self._seen: Set[int] = set()
        self.row = 0

    def step(self, done: Sequence[Tuple[str, str, str]], seconds: float) -> int:
        """After a step: its calls as (name, arguments, result) and how long they took. How many steps in a row brought nothing new."""
        new = waits = False
        for name, arguments, result in done:
            first, _, rest = result.partition("\n")
            if name == "command_status" or _RUNS_ON.search(first):
                waits = True        # neither news nor a circle
                continue
            # How long a command took stands in the first line, and is another number each time.
            key = hash((name, arguments, _TIMES.sub("#", first), rest))
            new = new or key not in self._seen
            self._seen.add(key)
        if new:
            self.row = 0
        elif done and not waits and seconds < WAITED:
            self.row += 1
        return self.row
