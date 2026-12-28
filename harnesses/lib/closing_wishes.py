"""How much a person may have asked for in one message, by their words alone (#2066).

A model that says that nothing is left is not to be taken at its word: on a test desktop a small one (gpt-oss-20b) wrote one of two notes,
booked one of three events and never said which gift it liked best, and each time it said "nothing" (28 December). So the turn ends early
only when as many acts are done as the words can hold wishes. Counted too high, the model is asked once more, as it always was; counted too
low, a wish is lost. Every doubt therefore counts as a wish. Rules over words, no model in them."""

from __future__ import annotations

import re
from typing import Optional

# Each may begin another wish: "a note, a call and a run", "then open it", "milk & bread". Not "with" and not a colon: what follows
# them is what goes into the note or whom the lunch is with.
_BETWEEN = re.compile(r"[,;&+/]|\n|[.!](?=\s+\S)|\b(?:and|then|also|plus|next|after|afterwards|too|as well|before|or|but|while)\b", re.I)
# Something to say, not only to do: the model has the last word.
_TO_ANSWER = re.compile(
    r"\?|\b(?:tell|say what|let me know|which|what|when|where|who|whose|why|how|explain|summari[sz]e|suggest|recommend|advise|think|check|find|"
    r"compare|list|read|if|unless|whether|is there|are there|do i|am i|can you|could you|show me what)\b", re.I)
# One act does not do it: "two notes", "every friday", "all my alarms".
_NUMBERS = "two|three|four|five|six|seven|eight|nine|ten|several|some|few|both|many|couple|pair|[2-9]|[1-9][0-9]+"
_THINGS = "notes|events|meetings|appointments|reminders|alarms|timers|calls|sessions|entries|apps|windows|lists|things|times|days|weeks|more"
_MORE_THAN_ONE = re.compile(
    r"\b(?:every|each|all|both|daily|weekly|monthly|yearly|weekdays?|weekends?|again|repeat\w*|recurring|rest|everything|"
    r"(?:%s)\s+(?:\w+\s+){0,2}(?:%s))\b" % (_NUMBERS, _THINGS), re.I)


def most(words: str) -> Optional[int]:
    """The most wishes these words can hold, or None when the model has to have the last word whatever was done."""
    if not words.strip() or _TO_ANSWER.search(words) or _MORE_THAN_ONE.search(words):
        return None
    return 1 + len(_BETWEEN.findall(words.strip().rstrip(".!")))
