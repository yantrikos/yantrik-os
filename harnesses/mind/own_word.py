"""Whose word a remembered fact is, in a chat that holds the desktop's agenda note (#2128, part 3).

With the person's message the desktop may send one note of its own, "What's going on for the person (from their calendar and notes ...)".
It is no reason to say that a fact they typed was noted after reading. But an entry of a calendar can hold the words of whoever sent an
invitation, and they stay in front of the model for the rest of the chat. So the safe case is the one that is named: in such a chat a
kept text is the person's when every word in it that says something is one they typed in this chat, in a sentence that asks nothing.
Everything else counts as noted after reading. The model's own better wording lands there too; that costs a label, not the note.
"""

from __future__ import annotations

import re
import unicodedata
from typing import FrozenSet, List

# The first line of the note, as the desktop writes it (crates/yantrik-brain/src/agenda/told.rs, `HEADER`; a test here holds the words).
AGENDA = "What's going on for the person (from their calendar and notes, read by the desktop):"
# Words that say nothing by themselves. No "no", "not", "never", "without", "always": those turn a sentence round, so they must be typed.
_COMMON = frozenset("a an and are as at be by for from had has have he her his i in is it its me my now of on or our person s she that the "
                    "their them they this to user was we were with you your".split())
_ASKS = frozenset("am are can could did do does has have how if is may might must shall should was were what when where whether which who whom "
                  "whose why will would".split())
_ENDS = re.compile("(?<=[.!?;\n\u3002\uff01\uff1f\u061f\u0964\uff1b])")
_QUESTION = "?\uff1f\u061f\u037e"
# Scripts written without spaces between words: compared by pairs of signs.
_UNSPACED = re.compile("[\u0e00-\u0eff\u1000-\u109f\u1780-\u17ff\u3040-\u30ff\u3400-\u9fff\U00020000-\U0003ffff]")


def _tokens(text: str) -> List[str]:
    """Words in one spelling: no case, no accents, no hidden signs."""
    out = []
    for c in unicodedata.normalize("NFKD", text.casefold()):
        kind = unicodedata.category(c)
        if kind in ("Mn", "Me", "Cf"):
            continue
        out.append(c if kind[0] in "LN" or kind == "Mc" else " ")
    found = []
    for word in "".join(out).split():
        if _UNSPACED.search(word) and len(word) > 1:
            found += [word[i:i + 2] for i in range(len(word) - 1)]
        else:
            found.append(word)
    return found


def said(typed: str) -> FrozenSet[str]:
    """The words of a message that state something: what is asked is not said."""
    found = set()
    for sentence in _ENDS.split(typed):
        words = _tokens(sentence)
        if words and not any(q in sentence for q in _QUESTION) and words[0] not in _ASKS:
            found.update(words)
    return frozenset(found)


def _same(a: str, b: str) -> bool:
    """One word, or the same with another ending ("changed", "changes"). Numbers and short words only as they are, but for an s."""
    if a == b:
        return True
    if not (a.isalpha() and b.isalpha()):
        return False
    if a + "s" == b or b + "s" == a:
        return min(len(a), len(b)) >= 3
    stem = 0
    for x, y in zip(a, b):
        if x != y:
            break
        stem += 1
    return stem >= 4 and max(len(a), len(b)) - stem <= 3 and min(len(a), len(b)) - stem <= 1


def is_agenda(note: str) -> bool:
    return note.split("\n", 1)[0].strip() == AGENDA


def is_theirs(kept: str, typed: FrozenSet[str]) -> bool:
    """Whether every word of `kept` that says something is one the person typed (`said`)."""
    words = [w for w in _tokens(kept) if w not in _COMMON]
    return bool(words) and all(any(_same(w, t) for t in typed) for w in words)
