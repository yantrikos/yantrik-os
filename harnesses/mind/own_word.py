"""Whose word a remembered fact is, on a turn that came with the desktop's agenda note (#2128, part 3).

With the person's message the desktop may send one note of its own, "What's going on for the person (from their calendar and notes ...)".
It is no reason to say that a fact they typed was noted after reading. But an entry of a calendar can hold the words of whoever sent an
invitation, and they stay in front of the model for the rest of the chat. So: a remember that uses a word of such a note, which the
person's own message does not hold, counts as noted after reading; any other is the person's.
"""

from __future__ import annotations

import re
import unicodedata
from typing import FrozenSet, List

# The first line of the note, as the desktop writes it (crates/yantrik-brain/src/agenda/told.rs, `HEADER`; a test here holds the words).
AGENDA = "What's going on for the person (from their calendar and notes, read by the desktop):"
# Words that say nothing about where a sentence came from. Everything not named here counts.
_COMMON = frozenset("a an and are as at be by for from had has have in is it its my now of on or our she he that the their them they this to was "
                    "we were will with you your his her not no yes me i s".split())


def words(text: str) -> FrozenSet[str]:
    plain = unicodedata.normalize("NFKC", text).casefold()
    return frozenset(re.findall(r"[^\W_]+", plain)) - _COMMON


def is_agenda(note: str) -> bool:
    return note.split("\n", 1)[0].strip() == AGENDA


def agenda_words(notes: List[str]) -> FrozenSet[str]:
    """The words of the agenda notes that came with a turn, without the desktop's own first line."""
    found: FrozenSet[str] = frozenset()
    for note in notes:
        if is_agenda(note):
            found |= words(note.partition("\n")[2])
    return found


def from_the_agenda(kept: str, agenda: FrozenSet[str], typed: str) -> bool:
    """Whether a remembered text holds a word of the agenda that the person did not type in this message."""
    return bool((words(kept) & agenda) - words(typed))
