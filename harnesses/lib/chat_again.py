"""The record of a chat, for a loop that was made again (#2128, point 2).

A new credential (the shell restarted, or gave a new token in the middle of a chat) makes the desktop's harness build the loop of that
conversation anew, and its first request held only the system text and the new message. `PerConversation` still has the record of the
chat (as Pi uses it): the last turns, as text, bounded, as data. What the loop must add is the private-read mark: when a turn of the
record read something private, the new conversation is marked before the first request, and when it cannot be marked the record is not used.
"""

from __future__ import annotations

from typing import Any, List


def usable(turn: Any, tools: Any, history: List[Any], handed: str = "") -> bool:
    """Whether the first request of this loop is given the record of the chat before the person's words.

    Never when the desktop has handed the chat over beside this message (`handed`, #2128 part 5): what stands in the chat on the screen
    is what the desktop says, and the record is not given as well."""
    if handed or history or not turn.chat[0]:
        return False                    # the loop has the chat itself, or there was none (a new chat is empty)
    names = tuple(getattr(turn, "chat_read", ()))
    if not names:
        return True
    mark = getattr(tools, "mark_earlier", None)
    return bool(mark is not None and mark(names))


def before(turn: Any, text: str) -> str:
    return turn.earlier_before(text)


# For a chat whose record is not used (it held something private, and the desktop could not mark the chat; a side chat it never can): the
# model is told in one line, so that it does not deny the earlier part. Nothing of what was said or read is in it.
NOT_IN_FRONT = ("[from the desktop, not the person] An earlier part of this chat is not in front of you: it held something that cannot be "
                "carried into this conversation. If they speak of it, say you no longer have it here; never say it did not happen.")


def held_back(turn: Any, history: List[Any], handed: str = "") -> bool:
    """Whether a record with private reads was left out of this chat's first request (`usable` said no), and the model is to be told.
    Not when the desktop's own text of the chat is in front of it."""
    return bool(not handed and not history and turn.chat[0] and tuple(getattr(turn, "chat_read", ())))


def told(text: str) -> str:
    return "%s\n\n%s" % (NOT_IN_FRONT, text)
