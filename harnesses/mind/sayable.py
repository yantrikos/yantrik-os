"""Which remembered notes the desktop's voice may read out (#2209).

The desktop decides of every answer whether it may be spoken: not after mail, a password, a page in the browser or a read that
nobody has named. The same word, asked at the moment a note is kept, is kept with the note: what might be said then may be said when
it is recalled. The model is not asked and is told nothing of it: to the model, and to every rule about commands and sending, a note
made after reading stays a note made after reading.

A note with no such word (an older one, one by another mind, a belief) is not for the voice. When somebody asks by voice and some of
what fits may be said and some may not, the first answer holds the ones that may, and says that there are more: one line nobody
asked for should not silence the chat. Asked again in the same turn, all of it is given, and the chat stays on the screen.
"""

from __future__ import annotations

from typing import Any, Callable, Dict, List, Optional, Tuple

# The `source` of a note: kept before anything was read; kept after a read, when the desktop might have spoken that very answer; kept
# after a read, and nothing more is known of it. Set by the front and never by the model.
PLAIN, SAID, READ = "mind", "said", "read"

Desktop = Callable[[], Dict[str, Any]]


def nobody() -> Dict[str, Any]:
    """No desktop that could be asked: nothing may be said, and nobody is known to have spoken."""
    return {}


def _ours(answer: Any, key: str) -> bool:
    """True only where the desktop says it of this very chat (`follows`)."""
    return isinstance(answer, dict) and answer.get("follows") is True and answer.get(key) is True


def source(read: bool, desktop: Desktop) -> str:
    """What to keep with a note that is made now."""
    if not read:
        return PLAIN
    return SAID if _ours(desktop(), "may_be_said") else READ


def may_be_said(own_source: Optional[str]) -> bool:
    """`own_source`: the source of a row that the server says the Mind itself wrote, and None for every other row."""
    return own_source in (PLAIN, SAID)


def parted(rows: List[Any], own: Callable[[Any], Optional[str]], desktop: Desktop) -> Tuple[List[Any], int]:
    """The rows to give now, and how many were held back: some only where both kinds are there and the question was spoken."""
    said = [row for row in rows if may_be_said(own(row))]
    if not said or len(said) == len(rows) or not _ours(desktop(), "spoken"):
        return rows, 0
    return said, len(rows) - len(said)


def more(held: int) -> str:
    return ("(%s too and may hold something from a mail or a page: reading them keeps this chat on the screen. If the lines above do not "
            "answer the question, recall again and all of it is given.)" % ("1 more note fits" if held == 1 else "%d more notes fit" % held))
