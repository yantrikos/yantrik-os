"""Is a mind going round in circles? (#1956)

A fixed number of steps cannot tell: of the forty longest runs of the coding bench nearly every step up to the limit was a new
one, and the limit cut them off in their work. What tells is that nothing new comes: each call of a step stands in the chat
already, with the very answer it brings now. In the chat, and not in a memory of its own: what had to leave the chat for room
is read again with good reason.
"""

from __future__ import annotations

import json
import re
from typing import Any, Dict, List, Sequence, Set, Tuple

SAY_AT = 4              # such steps in a row, and it is told
END_AT = 10             # and the request ends
# Deeds on the desktop are repeated on purpose: a key, a louder step, the next picture.
DEEDS_SAY_AT = 12
DEEDS_END_AT = 30
WAITED = 5.0            # seconds: such a step may be waiting for something, so it takes three of them to count as one
TOLD = "[from the desktop, not the person] You are going round in circles: "
GOES_ROUND = (TOLD + "%d steps in a row made calls you had made before and brought the same answers. If you are waiting for something, put the "
              "wait into the command (`sleep 10`). Otherwise take another way, or end and say what is done and what stands in the way. "
              "If it goes on like this the request is ended.")
REFUSED = TOLD + "%d steps in a row made calls you had made before, and something was refused. End now, and say what was refused."
ENDS = ("(stopped: %d steps in a row repeated what was done before and brought nothing new. What was done until then stays. "
        "Tell me what to do differently, or ask for a smaller part.)")
_TIMES = re.compile(r"\b\d+(?:\.\d+)?\s*(?:ms|m|min|s|sec|seconds)\b", re.I)
_OF_A_COMMAND = re.compile(r"(?:the command |exit code |still running)", re.I)
_RUNS_ON = re.compile(r"(?:the command is )?still running\b", re.I)
_WAITS = re.compile(r"\b(?:sleep|wait|watch|until|timeout)\b", re.I)
Done = Tuple[str, str, str]             # a call: its name, its arguments, its result


def _key(call: Done) -> int:
    name, arguments, result = call
    try:
        arguments = json.dumps(json.loads(arguments), sort_keys=True)
    except (ValueError, RecursionError):
        pass
    first, _, rest = result.partition("\n")
    if _OF_A_COMMAND.match(first):
        first = _TIMES.sub("#", first)          # how long it took is another number each time
    return hash((name, " ".join(re.sub(r"\\[nt]", " ", arguments).split()), first, rest))


def in_chat(messages: Sequence[Dict[str, Any]]) -> List[Done]:
    """The calls that stand in these messages, each with its result as it stands there now."""
    asked: Dict[Any, Tuple[str, str]] = {}
    found = []
    for m in messages:
        for call in m.get("tool_calls") or []:
            asked[call["id"]] = (call["function"]["name"], call["function"]["arguments"])
        if m.get("role") == "tool" and m.get("tool_call_id") in asked:
            found.append(asked[m["tool_call_id"]] + (str(m.get("content")),))
    return found


class Circles:
    """What one request's steps say, one after the other."""

    def __init__(self) -> None:
        self.steps = 0                  # in a row that brought nothing new
        self._weight = 0.0
        self._deeds = self._told = False

    def step(self, before: Sequence[Done], done: Sequence[Done], seconds: float) -> str:
        """After a step: what stood in the chat of this request before it, its own calls, how long they took. "" to go on, "say" to
        tell it, once in a row, "end" to end the request."""
        known: Set[int] = {_key(c) for c in before}
        # Waiting for a command is neither news nor a circle.
        calls = [c for c in done if c[0] != "command_status" and not _RUNS_ON.match(c[2])]
        if not calls:
            return ""
        if any(_key(c) not in known for c in calls):
            self.__init__()
            return ""
        slow = seconds >= WAITED
        if slow and any(_WAITS.search(c[1]) for c in calls):
            return ""
        self.steps += 1
        self._weight += 1 / 3 if slow else 1
        self._deeds = self._deeds or any(c[0] == "os_act" and not c[2].startswith(("failed", "REFUSED", "refused", "not run")) for c in calls)
        say, end = (DEEDS_SAY_AT, DEEDS_END_AT) if self._deeds else (SAY_AT, END_AT)
        if self._weight >= end - 0.01:
            return "end"
        if self._weight >= say - 0.01 and not self._told:
            self._told = True
            return "say"
        return ""
