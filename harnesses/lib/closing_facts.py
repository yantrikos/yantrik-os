"""What a sentence says that a receipt must hold (#2066): its numbers, times, dates, weekdays and names.

Rules over words, no model in them. `closing` asks `unknown(sentence, answer, arguments, today)` and drops the sentence for the
first kind of fact the desktop's own words do not hold. Where the answer states a kind of fact at all, only the answer counts:
80 asked and 65 read back makes "Volume is at 80" wrong. Only where the answer says nothing of that kind do the arguments.
"""

from __future__ import annotations

import re
from datetime import date, timedelta
from typing import Dict, List, NamedTuple, Optional, Set, Tuple

MONTHS = ("january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december")
DAYS = ("monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday")
_MONTH = r"(jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)\.?"
_ISO = re.compile(r"\b(\d{4})-(\d{2})-(\d{2})\b")
_DAY_MONTH = re.compile(r"\b(\d{1,2})(?:st|nd|rd|th)?\s+(?:of\s+)?%s\b(?:,?\s+(\d{4})\b)?" % _MONTH, re.I)
_MONTH_DAY = re.compile(r"\b%s\s+(\d{1,2})(?:st|nd|rd|th)?\b(?:,?\s+(\d{4})\b)?" % _MONTH, re.I)
_MONTH_ONLY = re.compile(r"\b(january|february|march|april|june|july|august|september|october|november|december)\b", re.I)
_CLOCK = re.compile(r"\b(\d{1,2}):(\d{2})\s*([ap]\.?m\.?)?(?!\w)", re.I)
_HOUR = re.compile(r"\b(\d{1,2})\s*([ap]\.?m\.?)(?!\w)", re.I)
_NOON = re.compile(r"\b(noon|midnight)\b", re.I)
_WEEKDAY = re.compile(r"\b(%s)s?\b" % "|".join(DAYS), re.I)
_RELATIVE = re.compile(r"\b(today|tonight|tomorrow|yesterday)\b", re.I)
_QUOTED = re.compile(r"[“\"]([^”\"]{1,80})[”\"]")
_NUMBER = re.compile(r"(?<![\w.])\d+(?:[.,]\d+)?(?![\w])")
_NAME = re.compile(r"[A-Z][\w'’-]*")
_WORD = re.compile(r"[a-z0-9][a-z0-9'’-]*", re.I)
_FIRST_PERSON = {"I", "I'm", "I’m", "I'll", "I’ll", "I've", "I’ve", "I'd", "I’d"}
_PLACE = " "


class Facts(NamedTuple):
    numbers: Set[str]
    times: Set[int]
    dates: Set[Tuple[Optional[int], int, int]]     # (year or None, month, day)
    months: Set[int]
    weekdays: Set[int]
    relative: Set[str]
    quoted: List[str]
    names: List[str]
    words: Set[str]


def _month(name: str) -> int:
    return next(i for i, m in enumerate(MONTHS, 1) if m.startswith(name.lower()[:3]))


def _minutes(hour: int, minute: int, half: Optional[str]) -> int:
    if half:
        hour = hour % 12 + (12 if half.lower().startswith("p") else 0)
    return hour * 60 + minute


def _number(text: str) -> str:
    text = text.replace(",", ".") if re.fullmatch(r"\d+,\d{1,2}", text) else text.replace(",", "")
    return text.rstrip("0").rstrip(".") if "." in text else text


def extract(text: str) -> Facts:
    """The facts a text states. Each kind is taken out of it before the next is looked for, so "15:00" is no number."""
    rest = text
    quoted: List[str] = []

    def take(pattern: "re.Pattern[str]", use) -> None:
        nonlocal rest
        for m in pattern.finditer(rest):
            use(m)
        rest = pattern.sub(_PLACE, rest)

    times: Set[int] = set()
    dates: Set[Tuple[Optional[int], int, int]] = set()
    numbers: Set[str] = set()

    def iso(m):
        dates.add((int(m[1]), int(m[2]), int(m[3])))
        numbers.add(m[1])

    take(_QUOTED, lambda m: quoted.append(m[1].strip()))
    take(_ISO, iso)
    take(_DAY_MONTH, lambda m: dates.add((int(m[3]) if m[3] else None, _month(m[2]), int(m[1]))))
    take(_MONTH_DAY, lambda m: dates.add((int(m[3]) if m[3] else None, _month(m[1]), int(m[2]))))
    take(_CLOCK, lambda m: times.add(_minutes(int(m[1]), int(m[2]), m[3])))
    take(_HOUR, lambda m: times.add(_minutes(int(m[1]), 0, m[2])))
    take(_NOON, lambda m: times.add(720 if m[1].lower() == "noon" else 0))
    weekdays = {DAYS.index(m[1].lower()) for m in _WEEKDAY.finditer(rest)}
    months = {_month(m[1]) for m in _MONTH_ONLY.finditer(rest)}
    relative = {m[1].lower() for m in _RELATIVE.finditer(rest)}
    numbers |= {_number(m[0]) for m in _NUMBER.finditer(rest)}
    names: List[str] = []
    for m in _NAME.finditer(rest):
        before = rest[:m.start()]
        start, word = before.rstrip(), m[0]
        if (not start or start[-1] in ".!?:" or "\n" in before[len(start):] or word in _FIRST_PERSON or word.lower() in DAYS
                or word.lower() in MONTHS or word.lower() in ("today", "tonight", "tomorrow", "yesterday")):
            continue
        names.append(re.sub(r"['’]s$", "", word))
    words = {w.lower() for w in _WORD.findall(text)}
    return Facts(numbers, times, dates, months | {d[1] for d in dates}, weekdays, relative, quoted, names, words)


def _full(dates) -> Set[date]:
    out = set()
    for y, m, d in dates:
        try:
            out.add(date(y, m, d))
        except (TypeError, ValueError):
            continue
    return out


def unknown(sentence: str, answer: str, arguments: str, today: date) -> str:
    """The first kind of fact in `sentence` that the desktop's answer (or, where it says nothing of that kind, the act's arguments)
    does not hold: "number", "time", "date", "weekday", "day" or "name". "" when it holds them all."""
    said, told, given = extract(sentence), extract(answer), extract(arguments)

    def pool(kind: str):
        return getattr(told, kind) or getattr(given, kind)

    if said.numbers - pool("numbers"):
        return "number"
    if said.times - pool("times"):
        return "time"
    days = pool("dates")
    # A date with no year is the next one that falls so; it must be one of the act's days.
    if any(not any((y in (None, d[0]) and (d[1], d[2]) == (m, n)) for d in days) for y, m, n in said.dates):
        return "date"
    if said.months - {d[1] for d in days}:
        return "date"
    real = _full(days)
    if said.weekdays - ({d.weekday() for d in real} | told.weekdays):
        return "weekday"
    for word in said.relative:
        want = {"today": today, "tonight": today, "tomorrow": today + timedelta(days=1), "yesterday": today - timedelta(days=1)}[word]
        if want not in real:
            return "day"
    held = told if told.words else given
    text = (answer if told.words else arguments).lower()
    if any(q.lower() not in text for q in said.quoted):
        return "name"
    if any(not {w.lower() for w in _WORD.findall(name)} <= held.words for name in said.names):
        return "name"
    return ""
