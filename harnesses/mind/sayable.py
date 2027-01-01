"""Which remembered notes the desktop's voice may read out (#2209).

A note is kept with one of four words, set by the front and never by the model:

- `mind`: made before anything was read in the chat.
- `said`: made after a read, and it may be said all the same: either it holds nothing but the person's own words of this very turn, or
  the desktop might have spoken an answer of this chat at that moment (its own judgement of what the chat has read).
- `unsaid`: made when it might not, because the chat had read mail, a password, a page in the browser or what nobody has named. Recalled,
  it keeps its chat on the screen as the mail itself would.
- `read`: made after a read, and nothing more is known: every note from before this was kept, and one made while an answer had to stay on
  the screen for itself alone. Recalled, it keeps that one answer on the screen, and so does a note by another mind or a belief.

To the model, and to every rule about commands and sending, the last three are the same: a note made after reading.
"""

from __future__ import annotations

import re
from typing import Any, Callable, Dict, Iterable, Optional

PLAIN, SAID, UNSAID, READ = "mind", "said", "unsaid", "read"

# The marks for the voice that go with a recall (`marks.rs` in yantrik-aloud knows them by these names): for the whole chat, for this answer.
WHOLE_CHAT, THIS_ANSWER = "memory_recall_not_plain", "memory_recall_unsure"
MARKS = (WHOLE_CHAT, THIS_ANSWER)

Desktop = Callable[[], Dict[str, Any]]

# Words that carry nothing of what was read: a note may hold them though the person did not say them.
_SMALL = frozenset("a an and are as at be been but by did do does for from had has have he her hers him his i in is it its me my of on or our she so "
                   "that the their theirs them they this to told us user wants was we were will with you your person persons s".split())


def nobody() -> Dict[str, Any]:
    """No desktop that could be asked."""
    return {}


def _tokens(words: Any) -> list:
    return re.findall(r"\w+", words.casefold()) if isinstance(words, str) else []


def in_their_words(note: Any, words: str) -> bool:
    """Whether every word of a note that says something is a word the person used in this turn: then nothing of a mail or a page is in it."""
    telling = [t for t in _tokens(note) if t not in _SMALL]
    return bool(telling) and set(telling) <= set(_tokens(words))


def source(read: bool, note: Any, words: str, desktop: Desktop) -> str:
    """What to keep with a note that is made now. `words`: the person's own of this turn, or none where they are not theirs alone."""
    if not read:
        return PLAIN
    if in_their_words(note, words):
        return SAID
    answer = desktop()
    # Only a clear word about this very chat (`follows`) counts; without one the note is as private as the chat could be.
    now = answer.get("voice_now") if isinstance(answer, dict) and answer.get("follows") is True else None
    return {"said": SAID, "this_answer": READ}.get(now if isinstance(now, str) else "", UNSAID)


def mark(sources: Optional[Iterable[Optional[str]]]) -> Optional[str]:
    """The mark for the voice that goes with a recall of rows with these sources: the source of a row that the server says the Mind itself
    wrote, and None for every other row. No rows that can be read (None): for the whole chat."""
    if sources is None:
        return WHOLE_CHAT
    sources = list(sources)
    if UNSAID in sources:
        return WHOLE_CHAT
    return None if all(s in (PLAIN, SAID) for s in sources) else THIS_ANSWER
