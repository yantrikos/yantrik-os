"""Whether a message asks for one plain thing and nothing else (#2066): one note, one event, one app to open, one setting.

Only such a request may end with its act. A model's "nothing is left" is not to be taken at its word (gpt-oss-20b said it with one of two
notes written, 28 December), and a list of all the ways to ask for two things is never whole: a review found "dentist on Monday at 9 lunch
with Tom on Tuesday at 12", "gym on Mondays", "open my notes to add milk". So what is plain is named here, and everything else, in any
language, goes the way it always went: the model is asked once more. Rules over words, no model in them."""

from __future__ import annotations

import re

NOTE, EVENT, OPEN, SOUND, BRIGHTNESS, STYLE, QUIET = "note", "event", "open", "sound", "brightness", "style", "quiet"

MOST = 140
_POLITE = re.compile(r"^(?:(?:hey|hi|ok|okay)[ ,]+)?(?:yantrik[ ,]+)?(?:(?:can|could|would|will) you[ ,]+)?(?:please[ ,]+)?|(?:[ ,]+please)?[ .!?]*$", re.I)

# Nothing of this stands in a plain request, whatever it is about: something between two things, more than once, for how long,
# something to answer.
_NOT_PLAIN = re.compile(
    r"[,;&+/|()\[\]{}<>\n\u2013\u2014]|\s-|-\s|[.!?:]\s|\?|"
    r"\b(?:and|then|also|plus|next|after|afterwards|too|as well|before|or|but|while|when|if|unless|until|till|along|addition|besides|together|"
    r"both|each|every|everyday|all|daily|weekly|monthly|yearly|weekdays?|weekends?|twice|again|repeat\w*|recurring|rest|everything|more|another|other|"
    r"second|two|three times|times|several|some|few|many|couple|pair|instead|except|without|"
    r"tell|say what|which|what|where|who|whose|why|how|explain|summari[sz]e|suggest|recommend|think|check|find|compare|"
    r"(?:mon|tues|wednes|thurs|fri|satur|sun)days)\b", re.I)
# A second thing to do, or a second thing to do it to.
_DO = r"open|show|book|schedule|add|put|plan|create|make|write|set|turn|remind|send|mail|email|delete|remove|move|rename|play|start|launch|close|search|look|mute|unmute|take|read|give|ask|invite|share|copy|save|change|update|cancel"
_THING = {
    NOTE: r"notes?", EVENT: r"events?|appointments?|calendar|reminders?|alarms?|timers?",
    SOUND: r"volume|sound|mute[ds]?|unmute|quieter|louder", BRIGHTNESS: r"brightness|brighter|dimmer", STYLE: r"dark|light|style|theme|mode",
    QUIET: r"do not disturb|notifications?|dnd",
}
_DAY = r"today|tonight|tomorrow|monday|tuesday|wednesday|thursday|friday|saturday|sunday"
_DATE = r"\d{1,2}(?:st|nd|rd|th)? (?:of )?(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*|(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]* \d{1,2}(?:st|nd|rd|th)?"
_WHEN = re.compile(r"\b(?:%s|%s)\b" % (_DAY, _DATE), re.I)
_CLOCK = re.compile(r"\b(?:at|noon|midday|midnight|\d{1,2}(?::\d\d)? ?(?:am|pm)|\d{1,2}:\d\d)\b", re.I)
_HOW_LONG = re.compile(r"\b(?:from|to \d|hours?|minutes?|mins?|days?|weeks?)\b", re.I)

_A_NOTE = re.compile(r"^(?:make|write|create|add|take|start|save|jot down)(?: me| down)? (?:an? |the )?(?:new |quick |short |little )?note(?: (.*))?$", re.I)
_AN_EVENT = re.compile(r"^(?:book|schedule|put|add|plan|set up)(?: me)? (.+)$", re.I)
_AN_APP = re.compile(r"^(?:open|launch|start|show me|show)(?: up)? (?:my |the )?([a-z]+(?: [a-z]+)?)$", re.I)
_A_SETTING = re.compile(r"^(?:set|turn|put|make|change|switch|mute|unmute|dim|raise|lower)\b[a-z0-9 %]*$", re.I)


def _others(kind: str) -> "re.Pattern[str]":
    return re.compile(r"\b(?:%s|%s)\b" % (_DO, "|".join(words for name, words in _THING.items() if name != kind)), re.I)


_OTHERS = {kind: _others(kind) for kind in (NOTE, EVENT)}


def one_plain_thing(words: str) -> str:
    """The kind of the one thing these words ask for, or "" when they may ask for more, or are not plain enough to say."""
    if not words.isascii():
        words = words.translate({0x2018: "'", 0x2019: "'", 0x201C: '"', 0x201D: '"'})
    words = _POLITE.sub("", words.strip())
    if not words.isascii() or not words or len(words) > MOST or _NOT_PLAIN.search(words):
        return ""
    words = " ".join(words.split())
    note = _A_NOTE.match(words)
    if note:
        rest = note.group(1) or ""
        return "" if _OTHERS[NOTE].search(rest) or re.search(r"\bnotes?\b", rest, re.I) or _WHEN.search(rest) else NOTE
    setting = _A_SETTING.match(words)
    if setting and len(words.split()) <= 8:
        kinds = [k for k in (SOUND, BRIGHTNESS, STYLE, QUIET) if re.search(r"\b(?:%s)\b" % _THING[k], words, re.I)]
        if len(kinds) == 1 and len(re.findall(r"\d+", words)) <= 1 and not re.search(r"\b(?:%s)\b" % _THING[NOTE], words, re.I):
            return kinds[0]
    app = _AN_APP.match(words)
    if app:
        return "" if re.search(r"\b(?:%s)\b" % _DO, app.group(1), re.I) or _WHEN.search(words) or _two_apps(app.group(1)) else OPEN
    event = _AN_EVENT.match(words)
    if event:
        rest = event.group(1)
        plain = len(_WHEN.findall(rest)) == 1 and len(_CLOCK.findall(re.sub(r"\bat (?=\d|noon|mid)", "", rest))) <= 1 and len(re.findall(r"\bat\b", rest, re.I)) <= 1
        thing = re.sub(r"\b(?:in|to|on) my calendar\b|\b(?:an? |the )?(?:event|appointment)\b", "", rest, flags=re.I)
        return EVENT if plain and not _HOW_LONG.search(rest) and not _OTHERS[EVENT].search(thing) and not re.search(
            r"\b(?:%s)\b" % _THING[EVENT], thing, re.I) else ""
    return ""


_APPS = frozenset("notes calendar mail email browser files terminal music photos settings weather editor calculator documents".split())


def _two_apps(name: str) -> bool:
    return len(_APPS.intersection(name.lower().split())) > 1
