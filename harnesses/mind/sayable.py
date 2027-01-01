"""Which remembered notes the desktop's voice may read out (#2209).

A note is kept with one of these words, set by the front and never by the model:

- `mind`: made before anything was read in the chat.
- `said`: made after a read, and it may be said all the same: either it is the person's own statement of this very turn, or the desktop
  might have spoken an answer of this chat at that moment (its own judgement of what the chat has read) and nothing of unknown origin
  was recalled in it.
- `unsaid`: made when it might not, because the chat had read mail, a password, a page in the browser or what nobody has named. Recalled,
  it keeps its chat on the screen as the mail itself would.
- `unsure`: made while an answer had to stay on the screen for itself alone, or with something of unknown origin in front of the model.
  Recalled, it keeps that one answer on the screen, and so does a note by another mind or a belief.
- `read`: made after a read, before the front told these apart. No note is given this word any more. The owner's word is that these older
  notes are read out (1 January 2027); codes and passwords in them are kept back by the desktop, as everywhere.

To the model, and to every rule about commands and sending, all but the first are the same: a note made after reading.
"""

from __future__ import annotations

import math
import unicodedata
from typing import Any, Callable, Dict, List, Optional

PLAIN, SAID, UNSAID, UNSURE, OLDER = "mind", "said", "unsaid", "unsure", "read"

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


# A message that asks is no statement of the person's: "does the mail say it is positive or negative?" holds every word of the mail's answer.
_ASKS = frozenset("am are can could did do does has have how is may might shall should was were what when where which who whom whose why will would".split())
_NOT = frozenset("no not never none nothing without cannot t".split())
# A longer message may be something they pasted.
SHORT = 200

# Reads of what is never said, by the app in the name the bridge writes. The desktop marks them and is asked; this is the front's own memory of
# them, for a mark that got lost on the way.
_PRIVATE_APPS = ("email", "mail", "vault", "browser", "password")


class Chat:
    """What this chat has read, as far as it decides about its notes. It only ever adds; a new chat is a new one."""

    def __init__(self) -> None:
        self.private = False        # mail, a password or a page: by the front's own count
        self.unsure = False         # a recalled note or belief of unknown origin is in front of the model
        self.words = ""             # the person's own message of this turn, or nothing
        self.turn_read = False      # this turn has read something besides memory

    def begin(self, words: str = "") -> None:
        self.words, self.turn_read = words, False

    def read(self, name: str) -> None:
        name = name.strip().lower()
        if name == THIS_ANSWER:
            self.unsure = True
        if name == WHOLE_CHAT or name.startswith(_PRIVATE_APPS) or name.startswith("web_") and not name.startswith(("web_search", "web_fetch")):
            self.private = True
        if not name.startswith("memory_"):
            self.turn_read = True


def _tokens(words: Any) -> List[str]:
    """Words and numbers; the signs that belong to a letter (a vowel in Hindi or Bengali) stay with it."""
    if not isinstance(words, str):
        return []
    folded = unicodedata.normalize("NFC", words).casefold()
    return "".join(c if c.isalnum() or unicodedata.category(c).startswith("M") else " " for c in folded).split()


def in_their_words(note: Any, chat: Chat) -> bool:
    """Whether the note is the person's own statement of this turn: they stated it and asked nothing, every word of the note that says something
    is theirs, neither says "not" where the other does not, and nothing but memory was read before it in this turn."""
    theirs, telling = _tokens(chat.words), [t for t in _tokens(note) if t not in _SMALL]
    if chat.turn_read or not theirs or not telling or len(chat.words) > SHORT or "?" in chat.words or theirs[0] in _ASKS:
        return False
    return set(telling) <= set(theirs) and bool(_NOT & set(theirs)) == bool(_NOT & set(_tokens(note)))


def source(read: bool, note: Any, chat: Chat, desktop: Desktop) -> str:
    """What to keep with a note that is made now."""
    if not read:
        return PLAIN
    if in_their_words(note, chat):
        return SAID
    if chat.private:
        return UNSAID
    answer = desktop()
    # Only a clear word about this very chat (`follows`) counts; without one the note is as private as the chat could be.
    now = answer.get("voice_now") if isinstance(answer, dict) and answer.get("follows") is True else None
    kept = {"said": SAID, "this_answer": UNSURE}.get(now if isinstance(now, str) else "", UNSAID)
    # A note of unknown origin is silent for its own answer only, and it is still in front of the model after that: what is kept of it
    # again stays of unknown origin.
    return UNSURE if kept == SAID and chat.unsure else kept


# How well a memory fits, by the engine's own score. Measured on a memory of some hundred notes (1 January 2027): the note that answers a question
# had 0.44 and more, and what merely came along stayed under six tenths of it.
CLEAR, NEAR = 0.4, 0.6


def _score(row: Dict[str, Any]) -> float:
    """A score that cannot be read counts as the best there is: the row is not passed over."""
    try:
        value = float(row.get("score"))     # type: ignore[arg-type]
    except (TypeError, ValueError, OverflowError):
        return 1.0
    return value if math.isfinite(value) else 1.0


def _fitting(rows: List[Dict[str, Any]]) -> List[Dict[str, Any]]:
    """The rows an answer can well have come from: where a memory fits clearly, all that fit clearly and those near the best; otherwise every row."""
    best = max((_score(row) for row in rows if row.get("kind") == "memory"), default=0.0)
    if best < CLEAR:
        return rows
    return [row for row in rows if _score(row) >= CLEAR or row.get("kind") == "memory" and _score(row) >= NEAR * best]


def mark(rows: Optional[List[Dict[str, Any]]], own: Callable[[Dict[str, Any]], Optional[str]]) -> Optional[str]:
    """The mark for the voice that goes with a recall of these rows, or none. `own`: the source of a row that the server says the Mind itself
    wrote, and None for every other row. No rows that can be read: for the whole chat. A note from a chat with mail counts wherever it
    stands; one of unknown origin only where the answer can have come from it, so that a line nobody asked for does not silence a good one."""
    if rows is None or any(own(row) == UNSAID for row in rows):
        return WHOLE_CHAT
    return None if all(own(row) in (PLAIN, SAID, OLDER) for row in _fitting(rows)) else THIS_ANSWER
