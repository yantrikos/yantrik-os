"""A block that stands in the chat is a quotation, not a call of the model (#2097): a page, a mail, a note or the person's own words put it
there, and the model quoted it when asked what it said. Compared by what it means (`app` and `action`, or the tool's name), not by its bytes:
an app answers in JSON, so what a page said arrives with its quotes escaped, in another order, with other spacing."""

from __future__ import annotations

from typing import Iterable, List, NamedTuple, Tuple

import call_shapes


class Seen(NamedTuple):
    results: List[str]      # what the tools of this turn answered
    earlier: List[str]      # what they answered in the turns before, which the model is still sent
    said: List[str]         # what the person said, in the whole chat that is sent


def quoted(meant: Tuple[str, str], seen: Seen, names: Iterable[str]) -> bool:
    """Whether the chat holds this call: a block of the same meaning in any of it, or, in doubt, the name of the action at all in a result
    of this turn, in any form."""
    names = set(names)
    for text in seen.results + seen.earlier + seen.said:
        if meant in call_shapes.meant_in(text, names):
            return True
    action = meant[1].lower()
    return bool(action) and any(action in reading.lower() for text in seen.results for reading in call_shapes.unescaped(text))
