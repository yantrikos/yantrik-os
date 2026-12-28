"""The desktop's own line for an act that finishes a request (#2066): one line for each act, made from the shell's answer and never from
what the model wrote. The shapes are the apps' and the shell's own (`apps/notes` answer.rs, `apps/calendar` form.rs, `control_levels`,
`control_theme`, `control.rs`, `mind_landing.rs` and `show_app.rs` of crates/yantrik-ui and yantrik-shell-core); an answer that does
not have the shape makes no line, and the loop goes on as before."""

from __future__ import annotations

import json
import re
import unicodedata
from datetime import datetime
from typing import Any, Callable, Dict, Mapping, NamedTuple, Optional, Tuple

DAYS = ("Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday")
MONTHS = ("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")
MOST_TITLE = 80
_LINK = re.compile(r"https?://|www\.|\]\(|\b[\w-]+\.(?:com|org|net|io|app|dev)\b|\b[\w-]+\.[a-z]{2,}/", re.I)
_DOUBLE_QUOTES = dict.fromkeys(map(ord, "\"“”„‟«»″‶〝〞＂"), "’")
_ON = re.compile(r"^(\d{4}-\d{2}-\d{2})(?: (\d{2}:\d{2}))?$")
_COMING_UP = re.compile(r"^(.{1,60}?) is coming up\b")
_NOT_WITH_THE_PERSON = ("mind-view", "nowhere", "")

Line = Callable[[Mapping[str, Any], Mapping[str, Any], datetime], str]


def body_of(told: str) -> Dict[str, Any]:
    """The JSON an act prints under its `accepted:` line, or {}."""
    at = re.search(r"^\{", told, re.M)
    try:
        body, _ = json.JSONDecoder().raw_decode(told[at.start():]) if at else ({}, 0)
    except (ValueError, RecursionError):
        return {}
    return body if isinstance(body, dict) else {}


def _text(value: Any) -> str:
    return value.strip() if isinstance(value, str) else ""


def _title(body: Mapping[str, Any], args: Mapping[str, Any], *keys: str) -> str:
    """A title for a line: the answer's, or the arguments' when the answer does not repeat it; one line, at most 80 characters, and none at
    all when it holds a link."""
    raw = next((_text(body[k]) for k in keys if _text(body.get(k))), "") or _text(args.get("title"))
    # No title ends its own quotation and says a sentence of the desktop's, and none turns the reading direction round.
    raw = " ".join(raw.translate(_DOUBLE_QUOTES).split())
    raw = "".join(c for c in raw if unicodedata.category(c)[0] != "C")
    return "" if _LINK.search(raw) else raw[:MOST_TITLE].strip()


def _quoted(title: str) -> str:
    return " “%s”" % title if title else ""


def _number(value: Any) -> Optional[int]:
    return int(value) if isinstance(value, (int, float)) and not isinstance(value, bool) and 0 <= value <= 100 else None


def _saved(body: Mapping[str, Any]) -> bool:
    return body.get("saved") is True


def _new_note(args: Mapping[str, Any], body: Mapping[str, Any], now: datetime) -> str:
    return "The note%s is saved." % _quoted(_title(body, args, "title")) if _saved(body) else ""


def _append(args: Mapping[str, Any], body: Mapping[str, Any], now: datetime) -> str:
    title = _title(body, args, "title")
    return "The text is added to %s." % ("“%s”" % title if title else "the note") if _saved(body) else ""


def _event(args: Mapping[str, Any], body: Mapping[str, Any], now: datetime) -> str:
    found = _ON.match(_text(body.get("on")))
    try:
        day = datetime.strptime(found.group(1), "%Y-%m-%d").date() if found else None
    except ValueError:
        day = None
    if day is None:
        return ""
    far = not 0 <= (day - now.date()).days <= 365
    return "The event%s is on your calendar for %s %d %s%s%s." % (
        _quoted(_title(body, args, "added", "title")), DAYS[day.weekday()], day.day, MONTHS[day.month - 1], " %d" % day.year if far else "",
        " at " + found.group(2) if found.group(2) else "")


def _opened(args: Mapping[str, Any], body: Mapping[str, Any], now: datetime) -> str:
    """Only where the answer says that the app is with the person: `open_app`'s `shown: person`, or `show_to_person`'s receipt that it
    is coming up (an app id in `shown`, never `mind-view` or `nowhere`)."""
    shown = body.get("shown")
    if _text(body.get("note")):     # "already open, not raised": more to say than one line
        return ""
    if shown == "person":
        name = " ".join(_text(body.get("launching") or body.get("describe_as")).split())
        verb = "open"
    else:
        found = _COMING_UP.match(" ".join(_text(body.get("answer")).split()))
        name = found.group(1) if found and isinstance(shown, str) and shown not in _NOT_WITH_THE_PERSON else ""
        verb = "coming up"
    return "" if not name or _LINK.search(name) else "%s is %s." % (name[:1].upper() + name[1:MOST_TITLE], verb)


def _volume(args: Mapping[str, Any], body: Mapping[str, Any], now: datetime) -> str:
    level = _number(body.get("volume"))
    return "" if level is None else "Volume is at %d percent%s." % (level, ", and muted" if body.get("muted") is True else "")


def _mute(args: Mapping[str, Any], body: Mapping[str, Any], now: datetime) -> str:
    muted = body.get("muted")
    if not isinstance(muted, bool):
        return ""
    return _volume(args, body, now) or ("Sound is muted." if muted else "Sound is on.")


def _brightness(args: Mapping[str, Any], body: Mapping[str, Any], now: datetime) -> str:
    level = _number(body.get("level"))
    return "" if level is None else "Brightness is at %d percent." % level


def _flag(key: str, yes: str, no: str) -> Line:
    return lambda args, body, now: yes if body.get(key) is True else no if body.get(key) is False else ""


def _anyway(args: Mapping[str, Any], now: datetime) -> bool:
    return True


def _named(args: Mapping[str, Any], now: datetime) -> bool:
    return bool(_text(args.get("title")))


def _event_ok(args: Mapping[str, Any], now: datetime) -> bool:
    """Asked for on a real date, not in the past, with nobody to invite."""
    try:
        day = datetime.strptime(str(args.get("date")), "%Y-%m-%d")
        when = day if args.get("all_day") else datetime.strptime("%s %s" % (args["date"], args.get("time")), "%Y-%m-%d %H:%M")
    except (ValueError, KeyError, TypeError):
        return False
    return not args.get("attendees") and (when.date() >= now.date() if args.get("all_day") else when >= now)


def _opens(args: Mapping[str, Any], now: datetime) -> bool:
    return bool(_text(args.get("name")) or _text(args.get("target")) or _text(args.get("app")))


class Act(NamedTuple):
    allowed: Callable[[Mapping[str, Any], datetime], bool]
    line: Line
    sets: str = ""      # what it sets: a later act that sets the same makes the earlier line untrue


# Named is what may: by the names the apps publish. Not `files_go` (what is in the folder is often the point).
ACTS: Dict[Tuple[str, str], Act] = {
    ("notes", "new_note"): Act(_named, _new_note),
    ("notes", "append"): Act(_named, _append),
    ("calendar", "add_event"): Act(_event_ok, _event),
    ("shell", "open_app"): Act(_opens, _opened),
    ("shell", "show_to_person"): Act(_opens, _opened),
    ("shell", "set_volume"): Act(_anyway, _volume, "sound"),
    ("shell", "set_mute"): Act(_anyway, _mute, "sound"),
    ("shell", "set_brightness"): Act(_anyway, _brightness, "brightness"),
    ("shell", "set_dark_style"): Act(_anyway, _flag("dark", "The dark style is on.", "The light style is on."), "style"),
    ("shell", "set_do_not_disturb"): Act(_anyway, _flag("do_not_disturb", "Do not disturb is on.", "Do not disturb is off."), "do_not_disturb"),
}
