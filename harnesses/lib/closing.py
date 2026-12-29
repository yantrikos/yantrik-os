"""The closing comes with the act (#2066): the rules.

With every act the model says what of the request is still left after it (`still_to_do` in the schema of `os_act`). It never writes
the closing. The turn ends with the act, with no further call to the model, when nothing is left, the person's words ask for one plain
thing (`closing_asked`), the act is that thing and its answer says that it is done. The desktop says what it did, from its own answer
(`closing_lines`). Only the Mind's loop (`plain_loop`, switched on by `MindFront`) knows the field; the bridge, the cards, the trail and
the conversation never see it. Rules over words, no model in them; `YANTRIK_MIND_CLOSING=0` switches it all off.
"""

from __future__ import annotations

import copy
import json
import os
import re
from datetime import datetime
from typing import Any, Dict, List, Mapping, NamedTuple, Optional, Set, Tuple

import closing_asked
import closing_lines

FIELD = "still_to_do"
SWITCH = "YANTRIK_MIND_CLOSING"
DESCRIPTION = ("Always say it: what of the person's request is still to do or to answer after this act, in a few words (\"book the "
               "haircut\", \"tell them what else is on that day\"), or \"nothing\". With \"nothing\" the desktop itself tells them that it "
               "is done and shows it, and you are not called again. Opening an app to show the result, or saying that it is done, is not "
               "something left.")
_NOTHING = frozenset(("nothing", "none", "nothing left", "nothing else", "nothing more"))
MOST_DEPTH = 24
# What a bridge answer says of a settled act, and of one that the person was asked about first.
_DONE = re.compile(r"^accepted: True, settled: True$", re.M)
_ASKED = "asked and allowed this once"
_BAD_START = ("failed:", "refused:", "refused ", "refused\u2014", "not run", "the arguments were not valid", "stopped")
# What the Mind may have done in the turn before an act that ends it: look at the list and at the desktop's own apps.
_LISTS = ("os_list", "os_apps")
_OWN_APPS = ("shell", "notes", "calendar")


class Outcome(NamedTuple):
    text: str       # the desktop's line that ends the turn, or "" when the loop goes on
    why: str        # why the loop goes on; "" when it ends
    act: str = ""   # app.action

    def log(self) -> str:
        return "closing: ended (%s)" % self.act if self.text else "closing: goes on (%s)" % self.why

    def word(self) -> str:
        """The same for the turn's line in the journal (#2128): a name, never a word of the person's."""
        return "ended(%s)" % self.act if self.text else "no(%s)" % self.why


def enabled(env: Optional[Mapping[str, str]] = None) -> bool:
    return (os.environ if env is None else env).get(SWITCH, "1").strip() != "0"


def with_field(schemas: List[Dict[str, Any]]) -> List[Dict[str, Any]]:
    """The tools as the model gets them: `os_act` with one more field, asked for with every act in its words and not in `required`: Groq
    refuses a call that lacks a required one, and the request ended there. The others, and the bridge's own list, as they are. A yes or no
    did not do (28 December): left to choose, the model never gave it, and asked, it said no to a request that it had just done. Naming what is left makes it look at the request again; missing or empty, the loop goes on."""
    out = []
    for schema in schemas:
        if (schema.get("function") or {}).get("name") == "os_act":
            schema = copy.deepcopy(schema)
            parameters = schema["function"].setdefault("parameters", {"type": "object"})
            parameters.setdefault("properties", {})[FIELD] = {"type": "string", "description": DESCRIPTION}
        out.append(schema)
    return out


def _strip(value: Any, found: List[Any], depth: int = 0) -> Any:
    """`value` without the field at any depth; what it held is added to `found`. An `args` that is a JSON text (yos-mcp accepts that, a
    local model sends it) is read, cleaned and written back; one that does not parse is left as it is."""
    if depth > MOST_DEPTH:
        return value
    if isinstance(value, list):
        return [_strip(child, found, depth + 1) for child in value]
    if not isinstance(value, dict):
        return value
    kept = {}
    for key, child in value.items():
        if key == FIELD:
            found.append(child)
            continue
        if key == "args" and isinstance(child, str):
            try:
                # As yos-mcp reads it: a local model writes real line breaks into the text, and a strict reading let the field pass.
                inner = json.loads(child, strict=False)
            except (ValueError, RecursionError):
                inner = None
            if isinstance(inner, (dict, list)):
                here: List[Any] = []
                cleaned = _strip(inner, here, depth + 1)
                if here:
                    found += here
                    child = json.dumps(cleaned, ensure_ascii=False)
            kept[key] = child
        else:
            kept[key] = _strip(child, found, depth + 1)
    return kept


def _nothing_left(value: Any) -> bool:
    return isinstance(value, str) and value.strip(" .!\"'").lower() in _NOTHING


def take_out(calls: List[Dict[str, str]]) -> Tuple[List[Dict[str, str]], Set[str]]:
    """The calls of a step without the field anywhere in their arguments, and the ids of the calls after which nothing is
    left. More than one answer in a call must all say so. A call that does not hold the field is the same bytes."""
    out, finishing = [], set()
    for call in calls:
        try:
            given = json.loads(call["arguments"], strict=False) if call["arguments"].strip() else None
        except (ValueError, RecursionError):
            given = None
        found: List[Any] = []
        clean = _strip(given, found) if isinstance(given, dict) else given
        if found:
            if all(_nothing_left(value) for value in found):
                finishing.add(call["id"])
            call = dict(call, arguments=json.dumps(clean, ensure_ascii=False))
        out.append(call)
    return out, finishing


def _json(text: str) -> Dict[str, Any]:
    try:
        given = json.loads(text, strict=False)
        return given if isinstance(given, dict) else {}
    except (ValueError, RecursionError):
        return {}


def _act_of(call: Dict[str, str]) -> Optional[Tuple[str, str, Dict[str, Any]]]:
    if call["name"] != "os_act":
        return None
    given = _json(call["arguments"])
    args = given.get("args")
    if isinstance(args, str):
        args = _json(args)
    return str(given.get("app")), str(given.get("action")), args if isinstance(args, dict) else {}


def _failed(told: str) -> bool:
    return told.lstrip().lower().startswith(_BAD_START)


def _done(told: str) -> bool:
    return bool(_DONE.search(told)) and not _failed(told)


class Ledger:
    """Whether everything before this step in the turn was only a look at the list or at the desktop's own apps. Anything else (an act,
    another tool, another app, a refusal) and the loop goes on."""

    def __init__(self) -> None:
        self.clean = True

    def record(self, calls: List[Dict[str, str]], refused: bool = False) -> None:
        self.clean = self.clean and not refused and all(self._a_look(call) for call in calls)

    @staticmethod
    def _a_look(call: Dict[str, str]) -> bool:
        return call["name"] in _LISTS or (call["name"] == "os_describe" and _json(call["arguments"]).get("app") in _OWN_APPS)


def close(calls: List[Dict[str, str]], told: Mapping[str, str], finishing: Set[str], ledger: Ledger, words: str = "",
          clear: bool = True, refused: bool = False, now: Optional[datetime] = None) -> Outcome:
    """Whether this step ends the turn, and with what. `told` is each call's stored result, `finishing` the ids after which nothing is left, `words`
    the person's own, `clear` whether the loop itself has nothing pending (no cut-off reply, Stop, push, circle or file asked for). The
    ledger is told of the step afterwards, whatever the answer."""
    try:
        return _decide(calls, told, finishing, ledger, words, clear, refused, now or datetime.now())
    finally:
        ledger.record(calls, refused)


def _decide(calls, told, finishing, ledger, words, clear, refused, now) -> Outcome:
    def goes_on(why: str) -> Outcome:
        return Outcome("", why)

    if len(calls) != 1:
        return goes_on("several_calls")
    call = calls[0]
    if call["id"] not in finishing:
        return goes_on("still_to_do")
    act = _act_of(call)
    listed = closing_lines.ACTS.get(act[:2]) if act else None
    if listed is None or not listed.allowed(act[2], now):
        return goes_on("not_listed")
    if refused or not ledger.clean:
        return goes_on("earlier_step")
    if not clear:
        return goes_on("not_clear")
    # The model said that nothing is left; the person's own words decide whether that can be.
    kind, rest = closing_asked.one_plain_thing(words)
    if kind != listed.kind:
        return goes_on("not_plain")
    answer = told.get(call["id"], "")
    if not _done(answer):
        return goes_on("not_done")
    if _ASKED in answer:
        return goes_on("asked")
    body = closing_lines.body_of(answer)
    if not closing_asked.is_all_of_it(kind, rest, act[2], str(body.get("launching") or body.get("describe_as") or "")):
        return goes_on("not_all_of_it")
    line = listed.line(act[2], body, now)
    return Outcome(line, "", "%s.%s" % act[:2]) if line else goes_on("no_line")
