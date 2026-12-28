"""Whether a message asks for one plain thing and nothing else, and whether an act was all of it (#2066).

Only such a request may end with its act. A model's "nothing is left" is not to be taken at its word (gpt-oss-20b said it with one of two
notes written, 28 December), and a list of all the ways to ask for more is never whole: three reviews each found new ones. So it is done the
other way round. A few whole sentences are named as plain (one note, one everyday event with its day, one app, one setting now), and then
every word of the request that means something has to be found again in what was done. Everything else, in any language, goes the way it
always went: the model is asked once more. Rules over words, no model in them."""

from __future__ import annotations

import re
from typing import Any, Mapping, Tuple

NOTE, EVENT, OPEN, SOUND, BRIGHTNESS, STYLE, QUIET = "note", "event", "open", "sound", "brightness", "style", "quiet"

MOST = 140
_POLITE = re.compile(r"^(?:(?:hey|hi|ok|okay) )?(?:yantrik )?(?:(?:can|could|would|will) you )?(?:please )?")
# Nothing of this stands in a plain request: something between two things, more than once, something to answer.
_NOT_PLAIN = re.compile(
    r"[^a-z0-9 :%'\"]|: |"
    r"\b(?:and|then|also|plus|next|after|too|before|or|but|while|when|if|unless|until|till|every|each|all|both|again|another|other|two|"
    r"tell|say what|which|what|where|who|whose|why|how|explain|suggest|recommend|think|check|find|compare)\b")

_DAY = (r"(?:today|tonight|tomorrow|monday|tuesday|wednesday|thursday|friday|saturday|sunday|"
        r"\d{1,2}(?:st|nd|rd|th)? (?:of )?%(m)s|%(m)s \d{1,2}(?:st|nd|rd|th)?)" % {
            "m": r"(?:january|february|march|april|may|june|july|august|september|october|november|december)"})
_CLOCK = r"(?:at )?(?:noon|midday|\d{1,2}(?::\d\d)?(?: ?(?:am|pm))?)"
# What an everyday entry in one's own calendar is called. Not "book a flight", "a table", "a taxi": that is more than an entry.
_EVERYDAY = (r"(?:lunch|dinner|breakfast|brunch|coffee|tea|drinks|(?:phone |video )?call|meeting|dentist|doctor|checkup|appointment|haircut|gym|"
             r"yoga|run|swim|walk|workout|class|lesson|session|interview|birthday|party|homework|study|rehearsal|training|practice)")
_WHO = r"(?: (?:with|for) (?!%s\b)[a-z']+(?: [a-z']+){0,2}?)?" % _DAY

_SHAPES: Tuple[Tuple[str, "re.Pattern[str]"], ...] = tuple((kind, re.compile("^(?:%s)$" % shape)) for kind, shape in (
    (NOTE, r"(?:make|write|create|add|take|start|jot down)(?: me)? (?:a |the )?(?:new |quick |short )?note(?P<rest> (?:called|named|titled|about|on|with|to|saying) .+)"),
    (EVENT, r"(?:book|schedule|add|put|plan)(?: me)?(?: an?| the| my)?(?P<rest> %s(?: session| class| appointment)?%s)(?: (?:in|on|to) my calendar)?"
            r"(?: (?:for|on|this))? (?:%s(?: %s)?|%s %s)" % (_EVERYDAY, _WHO, _DAY, _CLOCK, _CLOCK, _DAY)),
    (OPEN, r"(?:open|launch|start|show me|show)(?: my| the)?(?P<rest> [a-z]+(?: [a-z]+)?)"),
    (SOUND, r"(?:set|turn|put|change) the (?:volume|sound) (?:(?:to|at) \d{1,3} ?(?:%|percent)?|up|down|on|off)|"
            r"turn (?:up|down|on|off) the (?:volume|sound)|(?:mute|unmute)(?: the (?:sound|volume))?"),
    (BRIGHTNESS, r"(?:set|turn|put|change) the (?:screen )?brightness (?:(?:to|at) \d{1,3} ?(?:%|percent)?|up|down)|"
                 r"turn (?:up|down) the brightness|make the screen (?:brighter|dimmer)"),
    (STYLE, r"(?:turn on|switch to|change to|go to|use) (?:the )?(?:dark|light) (?:mode|style|theme)|make the screen dark"),
    (QUIET, r"turn (?:on|off) do not disturb|turn do not disturb (?:on|off)"),
))

# A note holds what one likes, and a model that copies the request into it has every word in the note: so a request for a note is not plain
# when it names another thing, a place for it, a time, or something to do on the desktop.
_NOT_IN_A_NOTE = re.compile(
    r"\b(?:remind\w*|alarms?|timers?|events?|appointments?|calendar|meetings?|notebooks?|folders?|tag\w*|labels?|categor\w+|pin\w*|favou?rites?|"
    r"volume|sound|mute|unmute|brightness|screen|dark|light|mode|notifications?|disturb|open|show|book|schedule|send|e?mail|delete|remove|lock|"
    r"dim|share|print|notes?|noon|midday|midnight|at \d+|\d+ ?(?:am|pm)|\d+:\d\d|%s)\b" % _DAY)

# Words of a request that need not come back in what was done.
_SMALL = frozenset("a an the my me our with about for to of on in called named titled saying from by at some three four five six seven eight nine ten "
                   "short quick new facts ideas things points tips steps reasons items words lines".split())


def one_plain_thing(words: str) -> Tuple[str, str]:
    """The kind of the one thing these words ask for, and the words that say which; ("", "") when they may ask for more."""
    if len(words) > MOST or "\n" in words.strip():
        return "", ""
    said = words.translate({0x2018: "'", 0x2019: "'", 0x201C: '"', 0x201D: '"'}).lower().strip()
    said = _POLITE.sub("", " ".join(said.rstrip(" .!").split()))
    said = said[:-len(" please")] if said.endswith(" please") else said
    if _NOT_PLAIN.search(said):
        return "", ""
    for kind, shape in _SHAPES:
        found = shape.match(said)
        if found:
            rest = (found.groupdict().get("rest") or "").strip()
            return ("", "") if kind == NOTE and _NOT_IN_A_NOTE.search(rest) else (kind, rest)
    return "", ""


def is_all_of_it(kind: str, rest: str, args: Mapping[str, Any], app: str = "") -> bool:
    """Whether the act holds every word of `rest` that means something. An app has to be the very one that was named: "open my budget" is not
    done when Documents is open, nor "open wifi settings" with Settings."""
    if kind == OPEN:
        plain = rest.replace(" ", "")
        return plain in {"".join(c for c in str(name).lower() if c.isalnum()) for name in (app, args.get("name"), args.get("app"), args.get("target")) if name}
    done = " ".join(str(value).lower() for value in args.values() if isinstance(value, (str, int, float)))
    held = set(re.findall(r"[a-z0-9]+", done))
    wanted = [word for word in re.findall(r"[a-z0-9]+", rest) if word not in _SMALL and len(word) > 1]
    return all(word in held or (len(word) > 4 and any(h.startswith(word[:len(word) - 1]) for h in held)) for word in wanted)
