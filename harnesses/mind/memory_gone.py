"""When memory is not there for a turn, the model is told, and what to say to the person (#2128, point 4).

One line from the desktop, in front of the person's words, for that turn only: the system text is the same bytes every turn, and
a line that says "now" must not outlive the turn it was true in. It carries no reason (the journal does): a reason is for the person
who runs the machine, and the model had better not guess at it.
"""

from __future__ import annotations

from typing import Any, Dict, List

LINE = ("[from the desktop, not the person] Memory is not available right now, so memory_* tools are not on your list and nothing "
        "in it can be read or kept this turn. If they ask for something from memory, or ask you to remember something, say so in one "
        "sentence and do not guess at it or say it was saved. Otherwise say nothing of it.")


def put(messages: List[Dict[str, Any]]) -> None:
    """The line in front of the message the person's words are in."""
    if messages and messages[-1].get("role") == "user" and isinstance(messages[-1].get("content"), str):
        messages[-1]["content"] = "%s\n\n%s" % (LINE, messages[-1]["content"])


def take_out(messages: List[Dict[str, Any]]) -> None:
    """After the turn: it was true then."""
    prefix = LINE + "\n\n"
    for message in messages:
        content = message.get("content")
        if message.get("role") == "user" and isinstance(content, str) and content.startswith(prefix):
            message["content"] = content[len(prefix):]
