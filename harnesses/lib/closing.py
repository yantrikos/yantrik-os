"""The closing sentence comes with the act (#2066): the rules.

An act may carry `then_say`, the sentence that ends the turn. When the act is on a short list, the desktop says it was done, nobody
was asked and nothing else of the turn went wrong, the turn ends there with no further call to the model: with the model's sentence
when everything in it stands in the desktop's own answer, otherwise with the desktop's own line, made here from the act and its
answer. Only the Mind's loop (`plain_loop`, switched on by `MindFront`) knows the field; the bridge, the cards, the trail and the
conversation never see it. Rules over words, no model in them; `YANTRIK_MIND_CLOSING=0` switches it all off.
"""

from __future__ import annotations

import copy
import json
import os
import re
from datetime import date, datetime
from typing import Any, Callable, Dict, List, Mapping, NamedTuple, Optional, Tuple

import closing_facts
import diligence

FIELD = "then_say"
SWITCH = "YANTRIK_MIND_CLOSING"
DESCRIPTION = ("Only when this act finishes everything that was asked: the one or two sentences you would close with. They are shown "
               "if the act succeeds, and no further step is taken. Leave it out when you must see the result first, or have more to do.")
MOST_CHARS, MOST_SENTENCES, MOST_LINES, MOST_DEPTH = 300, 2, 2, 24
# What a bridge answer says of a settled act, and of one that the person was asked about first.
_DONE = re.compile(r"^accepted: True, settled: True$", re.M)
_SHOWN = re.compile(r"^shown: person$", re.M)
_ASKED = "asked and allowed this once"
_BAD_START = ("failed:", "refused:", "refused ", "refused\u2014", "not run", "the arguments were not valid", "stopped")
_SECOND_DEED = re.compile(r"\b(?:also|as well|sent|send|sending|told|tell|invited|invite|reminded|shared|share|synced|synchronised|synchronized|"
                          r"deleted|moved|emailed|mailed|messaged|notified|texted|posted|forwarded|uploaded|cancell?ed|renamed|copied|paid)\b", re.I)
# What the receipt cannot say: how the rest of the day or the calendar is.
_CLAIMS = re.compile(r"\b(?:free|busy|nothing else|no (?:other|conflicts?)|conflicts?|clash\w*|overlap\w*|available|already)\b", re.I)
_LINK = re.compile(r"https?://|www\.|\]\(|\b[\w-]+\.(?:com|org|net|io|app|dev)\b", re.I)
_SKIPPED_KEYS = {"id", "filename", "path", "take_back", "object", "made_by", "to_change_it", "notice", "revision", "key"}
# What the Mind may do and read without it being something from outside: the apps' own acts, by the names they publish.
_INSIDE_TOOLS = ("os_apps", "os_describe", "more_tools", "memory_")
_INSIDE_ACTS = {("calendar", "events_between"), ("calendar", "update_own_event"), ("notes", "read_notes"), ("notes", "open_note"),
                ("notes", "append"), ("notes", "new_note"), ("calendar", "add_event"), ("shell", "files_new_file"), ("shell", "files_new_folder")}


class Outcome(NamedTuple):
    text: str       # what ends the turn, or "" when the loop goes on
    how: str        # "sentence", "line" or "dropped"
    why: str        # the reason's name for a line or a drop; never any words

    def log(self) -> str:
        return "closing: " + (self.how if not self.why else "%s (%s)" % (self.how, self.why))


def enabled(env: Optional[Mapping[str, str]] = None) -> bool:
    return (os.environ if env is None else env).get(SWITCH, "1").strip() != "0"


def with_field(schemas: List[Dict[str, Any]]) -> List[Dict[str, Any]]:
    """The tools as the model gets them: `os_act` with one more optional field. The others, and the bridge's own list, as they are."""
    out = []
    for schema in schemas:
        if (schema.get("function") or {}).get("name") == "os_act":
            schema = copy.deepcopy(schema)
            parameters = schema["function"].setdefault("parameters", {"type": "object"})
            parameters.setdefault("properties", {})[FIELD] = {"type": "string", "description": DESCRIPTION}
        out.append(schema)
    return out


def _strip(value: Any, depth: int = 0) -> Tuple[Any, List[Any]]:
    """`value` without the field at any depth, and what the field held, the outermost first. Too deep is left as it is: the loop
    refuses such a call itself."""
    if depth > MOST_DEPTH:
        return value, []
    found: List[Any] = []
    if isinstance(value, dict):
        if FIELD in value:
            found.append(value[FIELD])
        kept = {}
        for key, child in value.items():
            if key != FIELD:
                kept[key], inner = _strip(child, depth + 1)
                found += inner
        return kept, found
    if isinstance(value, list):
        kept_list = []
        for child in value:
            clean, inner = _strip(child, depth + 1)
            kept_list.append(clean)
            found += inner
        return kept_list, found
    return value, found


def take_out(calls: List[Dict[str, str]]) -> Tuple[List[Dict[str, str]], Dict[str, Any]]:
    """The calls of a step without the field anywhere in their arguments, and what each call said in it, by call id. A call that
    does not hold it is the same bytes."""
    out, said = [], {}
    for call in calls:
        try:
            given = json.loads(call["arguments"]) if call["arguments"].strip() else None
        except (ValueError, RecursionError):
            given = None
        clean, found = _strip(given) if isinstance(given, dict) else (given, [])
        if found:
            said[call["id"]] = found[0]
            call = dict(call, arguments=json.dumps(clean, ensure_ascii=False))
        out.append(call)
    return out, said


# ── what the turn so far holds ──────────────────────────────────────────

def _act_of(call: Dict[str, str]) -> Optional[Tuple[str, str, Dict[str, Any]]]:
    if call["name"] != "os_act":
        return None
    try:
        given = json.loads(call["arguments"])
        args = given.get("args") or {}
        return str(given.get("app")), str(given.get("action")), args if isinstance(args, dict) else {}
    except (ValueError, RecursionError, AttributeError):
        return None


def _reads_outside(call: Dict[str, str]) -> bool:
    """A page, a mail, a search, a command's output, another agent's answer: anything but the desktop's own state and acts."""
    if call["name"].startswith(_INSIDE_TOOLS):
        return False
    act = _act_of(call)
    return act is None or act[:2] not in _INSIDE_ACTS


def _failed(told: str) -> bool:
    return told.lstrip().lower().startswith(_BAD_START)


class Ledger:
    """What went wrong or came from outside in this turn, so far."""

    def __init__(self) -> None:
        self.spoiled = self.outside = False

    def record(self, calls: List[Dict[str, str]], told: Mapping[str, str], refused: bool = False) -> None:
        self.spoiled = self.spoiled or refused or any(_failed(told.get(c["id"], "")) for c in calls)
        self.outside = self.outside or any(_reads_outside(c) for c in calls)


# ── the acts on the list ────────────────────────────────────────────────

def _text(args: Mapping[str, Any], *names: str) -> str:
    return next((str(args[n]).strip() for n in names if isinstance(args.get(n), str) and args[n].strip()), "")


def _when(args: Mapping[str, Any]) -> Optional[datetime]:
    try:
        day = datetime.strptime(str(args.get("date")), "%Y-%m-%d")
        if args.get("all_day"):
            return day
        return datetime.strptime("%s %s" % (args["date"], args.get("time")), "%Y-%m-%d %H:%M")
    except (ValueError, KeyError, TypeError):
        return None


def _event_ok(args: Mapping[str, Any], now: datetime) -> bool:
    when = _when(args)
    if when is None or args.get("attendees"):
        return False
    return when.date() >= now.date() if args.get("all_day") else when >= now


class Act(NamedTuple):
    ok: Callable[[Mapping[str, Any], datetime], bool]
    line: Callable[[Mapping[str, Any], Mapping[str, Any], date], str]
    opens: bool = False


def _day(day: date, today: date) -> str:
    gap = (day - today).days
    return {0: "today", 1: "tomorrow"}.get(gap) or "%s %d %s" % (closing_facts.DAYS[day.weekday()].title(), day.day, closing_facts.MONTHS[day.month - 1].title())


def _event_line(args: Mapping[str, Any], body: Mapping[str, Any], today: date) -> str:
    title = _text(body, "added") or _text(args, "title")
    stated = str(body.get("on") or "").split()
    day = stated[0] if stated else _text(args, "date")
    clock = stated[1] if len(stated) > 1 else ("" if args.get("all_day") or body.get("all_day") else _text(args, "time"))
    try:
        return "%s, %s%s, is on your calendar." % (title, _day(datetime.strptime(day, "%Y-%m-%d").date(), today), " " + clock if clock else "") if title else ""
    except ValueError:
        return ""


def _percent(what: str, key: str) -> Callable[[Mapping[str, Any], Mapping[str, Any], date], str]:
    def line(args: Mapping[str, Any], body: Mapping[str, Any], today: date) -> str:
        value = body.get(key)
        return "%s is at %d percent." % (what, value) if isinstance(value, (int, float)) and not isinstance(value, bool) else ""
    return line


def _flag(key: str, yes: str, no: str, source: str = "body") -> Callable[[Mapping[str, Any], Mapping[str, Any], date], str]:
    return lambda args, body, today: yes if body.get(key) is True else no if body.get(key) is False else ""


def _title(template: str) -> Callable[[Mapping[str, Any], Mapping[str, Any], date], str]:
    return lambda args, body, today: template % (_text(body, "title") or _text(args, "title")) if _text(body, "title") or _text(args, "title") else ""


def _opened(args: Mapping[str, Any], body: Mapping[str, Any], today: date) -> str:
    name = _text(args, "name", "target", "app")
    return "%s is open." % (name[:1].upper() + name[1:]) if name else ""


_ANYWAY = lambda args, now: True  # noqa: E731
_ACTS: Dict[Tuple[str, str], Act] = {
    ("notes", "new_note"): Act(lambda a, n: bool(_text(a, "title")), _title("The note “%s” is there.")),
    ("notes", "append"): Act(lambda a, n: bool(_text(a, "title")), _title("The text is added to “%s”.")),
    ("calendar", "add_event"): Act(_event_ok, _event_line),
    ("shell", "open_app"): Act(lambda a, n: bool(_text(a, "name", "target", "app")), _opened, opens=True),
    ("shell", "show_to_person"): Act(lambda a, n: bool(_text(a, "name", "target", "app")), _opened, opens=True),
    ("shell", "set_volume"): Act(_ANYWAY, _percent("Volume", "volume")),
    ("shell", "set_mute"): Act(_ANYWAY, _flag("muted", "Sound is muted.", "Sound is on.")),
    ("shell", "set_brightness"): Act(_ANYWAY, _percent("Brightness", "level")),
    ("shell", "set_dark_style"): Act(_ANYWAY, _flag("dark", "The dark style is on.", "The light style is on.")),
    ("shell", "set_do_not_disturb"): Act(_ANYWAY, _flag("do_not_disturb", "Do not disturb is on.", "Do not disturb is off.")),
}


# ── the answer and the sentence ─────────────────────────────────────────

def _body(told: str) -> Dict[str, Any]:
    """The JSON an act prints under its `accepted:` line, or {}."""
    at = re.search(r"^\{", told, re.M)
    try:
        body, _ = json.JSONDecoder().raw_decode(told[at.start():]) if at else ({}, 0)
    except (ValueError, RecursionError):
        return {}
    return body if isinstance(body, dict) else {}


def _values(value: Any, depth: int = 0) -> List[str]:
    if depth > MOST_DEPTH:
        return []
    if isinstance(value, bool) or value is None:
        return []
    if isinstance(value, (str, int, float)):
        return [str(value)]
    kids = value.items() if isinstance(value, dict) else enumerate(value) if isinstance(value, list) else ()
    return [v for k, child in kids if k not in _SKIPPED_KEYS for v in _values(child, depth + 1)]


def _stated(told: str, body: Mapping[str, Any]) -> str:
    """What the desktop's answer states: its first line and the values of its JSON. Its fixed lines and ids say nothing."""
    first = next((l for l in told.splitlines() if l.strip() and not l.startswith(("accepted:", "revision:", "shown:", "state:", "(more"))
                  and _ASKED not in l and "The grant is spent" not in l), "")
    return "\n".join([first] + _values(body))


def _why_not_shown(said: str, stated: str, given: str, today: date) -> str:
    plain = said.strip()
    sentences = [s for s in re.split(r"(?<=[.!?])\s+", plain) if s.strip()]
    if len(plain) > MOST_CHARS or len(sentences) > MOST_SENTENCES or len(plain.splitlines()) > MOST_LINES:
        return "too_long"
    if re.search(r"^\s*\|.*\|\s*$", plain, re.M):
        return "table"
    if _LINK.search(plain):
        return "link"
    if "?" in plain or diligence.waits(plain):
        return "question"
    import plain_loop
    if plain_loop._ANNOUNCES.search(plain):
        return "announces"
    if _SECOND_DEED.search(plain):
        return "second_deed"
    if _CLAIMS.search(plain):
        return "claims_more"
    kind = closing_facts.unknown(plain, stated, given, today)
    return "" if not kind else "unknown_name" if kind == "name" else "unknown_fact"


def close(calls: List[Dict[str, str]], told: Mapping[str, str], said: Mapping[str, Any], ledger: Ledger,
          clear: bool = True, refused: bool = False, now: Optional[datetime] = None) -> Outcome:
    """Whether this step ends the turn, and with what. `told` is each call's stored result, `said` what each said in the field,
    `clear` whether the loop itself has nothing pending (no cut-off reply, Stop, push, circle or file asked for). The ledger is
    told of the step afterwards, whatever the answer."""
    try:
        return _decide(calls, told, said, ledger, clear, refused or ledger.spoiled, now or datetime.now())
    finally:
        ledger.record(calls, told, refused)


def _decide(calls, told, said, ledger, clear, refused, now) -> Outcome:
    def drop(why: str) -> Outcome:
        return Outcome("", "dropped", why)

    if len(calls) != 1:
        return drop("several_calls")
    call = calls[0]
    if refused or ledger.spoiled:
        return drop("spoiled")
    if ledger.outside:
        return drop("outside")
    if not clear:
        return drop("not_clear")
    act = _act_of(call)
    listed = _ACTS.get(act[:2]) if act else None
    if listed is None or not listed.ok(act[2], now):
        return drop("not_listed")
    answer = told.get(call["id"], "")
    if not _DONE.search(answer) or _failed(answer) or (listed.opens and not _SHOWN.search(answer)):
        return drop("not_done")
    if _ASKED in answer:
        return drop("asked")
    sentence = said.get(call["id"])
    if not isinstance(sentence, str) or not sentence.strip():
        return drop("no_sentence")
    body = _body(answer)
    given = "\n".join(_values(act[2]))
    why = _why_not_shown(sentence, _stated(answer, body), given, now.date())
    if not why:
        return Outcome(sentence.strip(), "sentence", "")
    line = listed.line(act[2], body, now.date())
    return Outcome(line, "line", why) if line else drop("no_line")
