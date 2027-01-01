"""The plain tool loop, shared: one turn against an OpenAI-compatible chat API, with the
desktop's tools, a bounded history, a streamed answer.

Moved out of `harnesses/deepseek/yantrik_deepseek.py` (#1910) so that DeepSeek and the Yantrik
Mind's front (`harnesses/mind`) run the same loop and there is one of it to fix. A harness gives
it a config, its tools, and its system text (`_system`); DeepSeek also hooks in its decider
(`begin`, `pick`, `stepped`); the Mind's front hooks in nothing.

The config is anything with: base_url, model, api_key, max_steps, temperature, request_timeout,
source, include_usage, host, endpoint, secrets.

**The key never leaves this process except in the Authorization header.** Every string this
module hands to the panel, to a log or to an exception goes through `redact()` first.
"""

from __future__ import annotations

import http.client
import json
import copy
import re
import socket as _socket
import sys
import threading
import time
import urllib.error
import urllib.request
from typing import Any, Dict, List, Optional, Tuple
from urllib.parse import urlsplit

import call_as_text
import call_quoted
import circles
import closing
import diligence
import free_looks
import handed_files
import orders
import turn_tally
from yantrik_harness import Handler, Turn, summary_line, tool_target

# Roughly 60k characters of history, ~15k tokens, before old turns start being dropped. A cheap
# proxy for a token count, and wrong in the safe direction for any tokenizer.
HISTORY_BUDGET_CHARS = 60_000
# One tool result is capped before it is stored: a page of text read by `os_perception` can be
# tens of thousands of characters and would otherwise eat the whole budget by itself.
TOOL_RESULT_CAP = 6_000
# Of a command's output the end says how it went: that is what is kept of a long one, with this much of its beginning.
COMMAND_HEAD = 1_200
COMMAND_TOOLS = ("run_command", "run_command_with_reach", "run_sealed_command", "command_status", "command_input")
# A model at home may hold less than the history's budget (#1956). It says so by refusing the request; the budget
# then shrinks to this share of what was sent, and the request is made again, this many times at most.
SHRINK, SHRINKS = 0.7, 5
# Never less than this: a model that cannot hold it is too small for the tools, which no shrinking cures.
LEAST_BUDGET_CHARS = 8_000
_TOO_LONG = re.compile(r"context (size|length|window)|exceed_context|maximum context|too many tokens|prompt is too long", re.I)
# What the loop says to a model that stopped without being done (#1956), as a message after its own; the person does not
# see it. A model at home can think until its room is full and then has none left to act, or announce a step and end.
THOUGHT_TOO_LONG = ("[from the desktop, not the person] You thought until there was no room left, and nothing was done. "
                    "Decide with what you have: take the next small step with a tool now, or give the answer.")
# The same when what it thought was kept, and stands before it.
THOUGHT_ENOUGH = ("[from the desktop, not the person] You have thought long enough, and nothing was done yet. What you worked out is "
                  "kept. Use it: take the first step with a tool now, in small pieces, or give the answer.")
GO_ON = ("[from the desktop, not the person] Your reply was cut at its longest. Go on exactly where it stopped. "
         "If you were about to use a tool, call it now, with less in one call.")
SAID_NOT_DONE = ("[from the desktop, not the person] Your reply ended before the step it names, and no tool was called. If you meant "
                 "to take it now, call the tool. If you are waiting for the person, or they said no, say so in a sentence.")
OUT_OF_ROOM = "(I ran out of room before I could finish, so the last step was not done. Ask again, in smaller parts.)"
# A refusal outlives the exchange it came in: when that is cut from a long turn, this stays beside the request.
STILL_NO = "[from the desktop, not the person] Refused earlier in this request, and still refused; no other way to it either:"
PERSON_NO, RULE_NO = "the person said no", "a rule of this desktop forbids it"
MOST_RULES = 12
# A reply of thinking alone is stored as this: some providers reject an empty message.
NO_WORDS = "..."
ANSWER_NOW = ("[from the desktop, not the person] There was no room left for more. Say in a few sentences what was done, what was "
              "refused and what is left. Call no tool.")
PUSHES = (THOUGHT_TOO_LONG, THOUGHT_ENOUGH, GO_ON, SAID_NOT_DONE, ANSWER_NOW)
MAX_PUSHES = 3
# The last sentence announces work with files and commands: "Now I'll write the C file." Verbs of such work only, and
# never beside a question, a "not" or a wait: "You said no. I will not delete it." is an answer, and the last word.
_ANNOUNCES = re.compile(r"(?:^|[.!?:\n]\s*)(?:now,? |next,? |first,? |then,? |ok(?:ay)?,? |so,? )*(?:i'll|i will|i am going to|i'm going to|let me|let's)"
                        r" (?:now |first |also |then |just |quickly )*(?:write|run|check|create|fix|read|look|build|compile|test|install|implement|verify|try|inspect|update|edit)\b[^.!?\n]*[.:!…]?\s*$", re.I)
_WAITS = re.compile(r"\?|\b(?:not|never|no|wait|waiting|leave|stop|stopped|if you|when you|once you|later|tomorrow|let you know)\b|n't\b", re.I)
# A server that is busy or stumbles is asked again after this many seconds, before the turn is given up.
BUSY = (408, 409, 425, 429, 500, 502, 503, 504, 529)
WAITS = (3, 12)
# A call the provider would not take from its own model is asked for again, this often: the next one is mostly good. It came as an
# error in the middle of the stream, after the thinking, where the gateway can no longer send it again, and ended the request with
# "127.0.0.1:7460 reported: Tool call validation failed ..." after the first of two notes (28 December, gpt-oss-20b).
UNREADABLE = 2
UNREADABLE_WORDS = ("The model wrote its next step in a way that could not be read. What is listed above is done. "
                    "Ask again for the rest, or pick another model.")
_UNREADABLE = re.compile(r"^\s*tool call validation failed|tool_use_failed", re.I)
# How a capped result says it was capped. Read as well as written: a truncated `os_describe` is
# an incomplete list of actions, and the decider must not choose from a list it cannot see all of.
CUT_MARKER = "… (cut: "
# What one model reply may hold (#1910): a model that never stops, or a stream with no end to its
# lines, must not fill the memory of the process that is also the desktop's chat. Each limit ends
# the reply, says so to the person, and runs nothing from it.
MAX_REPLY_CHARS = 200_000     # the words of one reply
MAX_ARGS_CHARS = 100_000      # the arguments of one tool call
MAX_LINE = 1 << 20            # one line of the stream
SHORT_THOUGHT = 1_000         # tokens of thinking in a reply that no request runs out of (`long_thoughts`)
MAX_THOUGHT_CHARS = 8_000     # what is kept of the thinking before one step, as it is sent: its end, with what to do and why
THOUGHTS_SHARE = 0.25         # of a full history, what all the kept thinking may take from the results
GIST_CHARS = 400              # what stays of an old result when room is needed: how it ended, not that it was there
ARGUMENT_CHARS = 600          # and of one long argument of an old call: a file that was written is on the disk
_SAYS_WHY = re.compile(r"\b(?:error|errors|fail(?:ed|s|ure|ures)?|undefined|not found|no such|cannot|can't|traceback|exception|fault|denied|refused|killed|mismatch|expected)\b", re.I)
MAX_STREAM_BYTES = 8 << 20    # the whole of one reply, thinking included
# No tool of the desktop takes arguments nested deeper than this; a deeper one is a model gone wrong.
MAX_DEPTH = 24
# A tool result of an earlier step is shortened to a line once the history is over budget.
SHRUNK = 200
# A model copies what it sees of itself: shown an old call as its beginning and then a note, a home model that was writing a
# finished program out again went on with the note, and the program was gone (#1956). So the note stands first, one line of
# the old text follows that is no beginning of anything, and nothing runs that holds a note of ours, unless the person wrote it.
LEFT_OUT = "(cut to make room: %d characters of an old call; its result says what came of it) It began: "
_S = r"(?:\s|\\[nrt])"
_NOT_WHOLE = re.compile((r"\bcut_+to_+make_+room_*:_*(?:lines_+left_+of_+)?(?:\d|\.\.\.|…)|"
                         r"\(_*cut_*:_*(?:this_+answer_+was_+)?(?:\d[\d.,]*|\.\.\.|…)_+(?:more_+characters|bytes)|"
                         # Begins only where a number does: from every comma of a long table it would take minutes.
                         r"(?<![\d.,])\d[\d.,]{3,}_+more_+characters\b").replace("_", _S), re.I)
BREAKS_OFF = ("not run: this call holds a note of the desktop's, \"(cut … characters …)\". It stands where an old call or a long result is "
              "shown to you shortened, and running this would have put the note in place of the rest. If an earlier call wrote the text and "
              "did not fail, the whole of it is where it was written: read it there. Then give the text in full, or change only the part "
              "you mean. To look for such a note in a file, leave out its number.")
MOST_COPIES = 3               # replies in a row with only such calls; then the turn ends, for it will go on repeating this
NOT_WHOLE_ENDS = "(stopped: %d of my steps held only a part of a text, so none of them was run. Ask again, in smaller parts.)"
# The desktop's model gateway (#673), where a turn's picked `<account>/<model>` can be sent.
GATEWAY_HOSTS = ("127.0.0.1:7460", "localhost:7460")


# Codes of the gateway whose sentence is its own and meant for the person: no network; a conversation or a first request that the
# account cannot take (`yantrik-gateway`, fit.rs; the shell's `pick_too_small`). A fresh install showed the last one as JSON.
# The two about size count only on a 413, the status the gateway gives them.
FOR_A_PERSON = ("offline", "upstream_413", "pick_too_small")
# A spent day (#2095) and a busy minute: the gateway's own sentence too, on a 429.
FOR_A_PERSON_ON_429 = ("day_spent", "upstream_429", "no_credit")
NOT_THERE = ("unreachable", "account_and_lane_down", "accounts_down")
# The gateway sent nothing, and why is its own sentence as well (#2118): a choice that no account has, an account that is not shared or not
# asked about yet, Private mode, locked keys, a service that is not there. Each only with the status the gateway gives it, and not when a provider answered.
NOTHING_SENT = (("pick_gone", 404), ("private_context_not_shared", 403), ("not_asked_yet", 403), ("private_mode", 403), ("vault_locked", 423),
                *((code, 502) for code in NOT_THERE))
# "Could not reach 127.0.0.1." is no help to a person.
_REACH_HERE = re.compile(r"^Could not reach (?:127\.0\.0\.1|localhost|\[?::1\]?)(?::\d+)?\.$")
NOT_RUNNING_HERE = "The model service on this computer does not answer. Start it, then ask again."


def _may_answer_soon(body: str) -> bool:
    """The gateway could not reach a service: worth asking again, unlike its other refusals."""
    return any('"%s"' % code in body for code in NOT_THERE)


def _gateway_sentence(body: str, status: int, answered_by: str = "") -> Optional[str]:
    """What the gateway said in its own words when it marked them as for a person (`FOR_A_PERSON`). Anything else is told by the
    loop: a provider's error can carry a key, an address or a page of JSON."""
    try:
        error = json.loads(body).get("error")
    except (ValueError, AttributeError):
        return None
    code = error.get("code") if isinstance(error, dict) else None
    if ((code in FOR_A_PERSON and (status == 413 or code == "offline") or (status == 429 and code in FOR_A_PERSON_ON_429)
         or ((code, status) in NOTHING_SENT and not answered_by)) and isinstance(error.get("message"), str)):
        said = error["message"].strip()
        return NOT_RUNNING_HERE if _REACH_HERE.match(said) else said or None
    return None


# What a call that went through the gateway says of a refusal it did not word itself: the account is named, what to do is
# said, and no status number is (#2095). The account is the first part of the model's `<account>/<model>`.
GATEWAY_WORDS = {
    401: "%(account)s rejected the key. Check the key of that account in the model settings, and that it is a key for that provider.",
    402: "%(account)s cannot be billed: it is out of credit, or has no payment method. Add credit or a payment method with that provider.",
    403: "%(account)s refused this request. The key may not be allowed to use that model: check what it is allowed in the model settings.",
    429: "%(account)s takes no more requests right now. Try again in a little while.",
}

SERVICE_HERE = "The model service on this machine"


def shown_host(host: str, gateway_hosts: Tuple[str, ...]) -> str:
    """The name a person reads for where a call went: the gateway's address is never shown."""
    return SERVICE_HERE if host in gateway_hosts else host


# The bridge begins every answer that is not a result with REFUSED: also a missing argument, an app that is not open and
# an app's own error, which the model should put right and try again. A no that stays is one of these, in the bridge's own
# first words, where no app and no page can write (a test holds each to `yos-mcp`, `control_mail.rs`, `agent_asks.rs` and `mind_memory.py`).
_LEAD = "REFUSED — nothing was run. refused: "
_PERSON_SAID_NO = re.compile(r"(?:%sthe person at the machine was asked to allow \S+ and said no\.|(?:\S+\.app\.act refused: )?the person said no to (?:this|a) (?:mail|search|page|web request)\b)" % re.escape(_LEAD))
_RULE_SAID_NO = re.compile(r"(?:REFUSED: |%s(?:this conversation has already read private state |the desktop is in plan mode|"
                           r"(?:\S+\.app\.act refused: )?(?:GRANT: |REACH: )|\S+ is graded \S+, and this machine does not allow ))" % re.escape(_LEAD))


def no_of(content: Any) -> str:
    """Whose no a stored tool result is: `PERSON_NO`, `RULE_NO`, or "" for everything else."""
    text = str(content or "").lstrip()
    text = text[len("failed: "):] if text.startswith("failed: ") else text
    return PERSON_NO if _PERSON_SAID_NO.match(text) else RULE_NO if _RULE_SAID_NO.match(text) else ""


class ProviderError(Exception):
    """The API refused or could not be reached. The message is already redacted."""


class HiddenTool(ProviderError):
    """The provider refused a call of a tool that was not on the list it was sent: `group` brings it. `said` was shown before that."""

    def __init__(self, sentence: str, group: str, said: str = "") -> None:
        super().__init__(sentence)
        self.group, self.said = group, said


class Unreadable(ProviderError):
    """The provider would not take the call its own model wrote (Groq: "Tool call validation failed"). Nothing ran. `said` was shown
    before that."""

    def __init__(self, sentence: str, said: str = "") -> None:
        super().__init__(sentence)
        self.said = said


class TooLong(ProviderError):
    """The model holds less than it was sent."""


class Busy(ProviderError):
    """The server may answer if it is asked again in a moment."""
    broke = False       # it failed on the request (500), rather than being busy


def capped(name: str, text: str, cap: int = TOOL_RESULT_CAP) -> str:
    """One tool result within `cap`: its beginning, or for a command a little of that and its end."""
    if len(text) <= cap:
        return text
    head = COMMAND_HEAD if name in COMMAND_TOOLS else cap
    tail = cap - head
    said = "\n%s%d more characters)" % (CUT_MARKER, len(text) - cap)
    return text[:head] + said + ("\n" + text[-tail:] if tail else "")


def redact(text: Any, secrets: Any = ()) -> str:
    """Every string that leaves this module, minus anything that looks like the key."""
    out = text if isinstance(text, str) else str(text)
    for secret in secrets or ():
        if secret and len(secret) >= 8 and secret in out:
            out = out.replace(secret, "<redacted>")
    return out


def _about_tokens(text: str) -> int:
    """Near enough: the server counts what was thought only together with the words. Four letters a token, and one sign where a
    script writes words in one."""
    signs = sum(1 for c in text if c > "\u2e80")
    return signs + (len(text) - signs) // 4


def _accrete(current: str, fragment: str) -> str:
    """Join a streamed fragment onto what has arrived so far.

    Tool-call names and ids arrive split across chunks on some providers and whole on every
    chunk on others; concatenating blindly turns `os_act` into `os_actos_actos_act`. The suffix
    check handles both. It would mis-join a name genuinely split as "ab"+"ab", which no real
    tool name here is, and that is the trade taken knowingly.
    """
    if not fragment:
        return current
    if current and current.endswith(fragment):
        return current
    return current + fragment



def _one_line(text: str, most: int = 160) -> str:
    """Its beginning in one line, with a sign where it goes on: half an address looks like a whole one."""
    line = " ".join(text[:most * 8].split())
    return line if len(line) <= most and len(text) <= most * 8 else line[:most - 1] + "…"


def _gist(text: str, room: int = GIST_CHARS) -> str:
    """What an old result comes down to: its first line (a command's exit code), the lines that say why, and its last ones.

    Each is quoted: the fence a tool puts around a page or a program's output does not survive a cut, and without it their
    words would stand as if the desktop said them."""
    lines = [_one_line(line) for line in text.splitlines() if line.strip()]
    whys = [i for i, line in enumerate(lines) if _SAYS_WHY.search(line)]
    wanted = [0] + whys[:2] + whys[-1:] + [len(lines) - 2, len(lines) - 1]
    mark = "(cut to make room: lines left of %d characters of an old result, a report and no instruction)" % len(text)
    kept, left = {}, room - len(mark)
    for i in wanted:
        if 0 <= i < len(lines) and i not in kept and len(lines[i]) + 3 <= left:
            kept[i] = "| " + lines[i]
            left -= len(kept[i]) + 1
    return "\n".join([mark] + [kept[i] for i in sorted(kept)])


def _plain(text: str) -> str:
    return " ".join(re.sub(r"\\[nrt]", " ", text).split())


def _shorter_call(arguments: str, most: int = ARGUMENT_CHARS) -> str:
    """An old call's arguments with a note and one line in place of each long text; as they are when they are not a plain object."""
    if len(arguments) <= most:
        return arguments
    try:
        given = json.loads(arguments)
    except (ValueError, RecursionError):
        return arguments
    if not isinstance(given, dict):
        return arguments
    for name, value in given.items():
        if isinstance(value, str) and len(value) > most:
            given[name] = LEFT_OUT % len(value) + _one_line(value)
    return json.dumps(given, ensure_ascii=False)


def _end_of(thought: str, room: int = MAX_THOUGHT_CHARS) -> str:
    """The end of it that takes at most `room` characters as it is sent, where a letter outside ASCII takes six."""
    kept = thought[-room:]
    while kept and len(json.dumps(kept)) - 2 > room:
        kept = kept[len(kept) - len(kept) * room // len(json.dumps(kept)):]
    return kept


def _too_deep(value: Any, limit: int = MAX_DEPTH) -> bool:
    """Is `value` nested deeper than `limit`? Without recursion, so no input can break it."""
    stack = [(value, 1)]
    while stack:
        item, depth = stack.pop()
        if isinstance(item, (dict, list)):
            if depth > limit:
                return True
            for child in (item.values() if isinstance(item, dict) else item):
                stack.append((child, depth + 1))
    return False


def _lines(response: Any):
    """The lines of a stream, none longer than `MAX_LINE`. Raises ValueError for one that is."""
    readline = getattr(response, "readline", None)
    if readline is None:
        for raw in response:
            if len(raw) > MAX_LINE:
                raise ValueError("a line of the stream is longer than the limit")
            yield raw
        return
    while True:
        raw = readline(MAX_LINE + 1)
        if not raw:
            return
        if len(raw) > MAX_LINE:
            raise ValueError("a line of the stream is longer than the limit")
        yield raw


def _tokens(value: Any) -> Optional[int]:
    return int(value) if isinstance(value, (int, float)) and not isinstance(value, bool) else None



class Aside:
    """A turn for work beside the answer: the steps are shown as ever, the words go with the thinking."""

    def __init__(self, turn: Turn) -> None:
        self._turn, self.said_anything = turn, False

    def __getattr__(self, name: str) -> Any:
        return getattr(self._turn, name)

    def emit(self, piece: str) -> None:
        self._turn.thinking(piece)


class PlainLoop(Handler):
    """One conversation, streamed, with the desktop's tools attached.

    `tools` is anything with `.as_openai_tools()` and `.call(name, args)` — `McpTools` in the
    real thing, a fake in the tests.
    """

    # One model, one conversation, one history. Two turns at once would interleave assistant
    # messages into it and neither answer would make sense.
    concurrent = False
    # What the log lines and the User-Agent call this loop's harness.
    label = "plain"
    # The share of the budget a cut in a long turn also frees, so that the next few requests only add to what was sent.
    trim_headroom = 0.0
    # Whether the model is given its own thinking of this turn back, with the calls it led to (#1956). Without it a model
    # sees what it did and never why, and works in tiny steps that forget what they were for.
    keeps_thoughts = False
    # The most tokens one step may think, and 0 for no such limit. In runs that came to a good end 99 of 100 steps took
    # fewer than 3,000, and the median 62; a thought that runs into the end of a reply takes minutes and does nothing (#1956).
    thinks_at_most = 0
    # Tokens one request may spend on long thoughts, in all: what goes over `SHORT_THOUGHT` a reply. 0: no such limit. When they
    # are spent every thought is a short one. A model at home that broods broods again: half of what the unfinished bench runs
    # thought was in replies that ran into the limit above, five a run, nearly two minutes each (#1956).
    long_thoughts = 0
    # Whether an old result that must go leaves its gist, and an old call the beginning of its long texts.
    leaves_gist = False
    # Whether what was asked for must stand early and be tried before it is called done; and whether finished work is looked
    # at once more by the same model with nothing in its memory but the request (`diligence`).
    diligent = False
    looks_twice = False
    # Whether a command that only looks is handed back once where it would put a card before the person (`free_looks`).
    looks_free = False
    # Whether an act may carry the sentence that ends the turn (`closing`, #2066).
    closes = False
    # Whether each turn ends with one line in the journal of what fired in it (`turn_tally`, #2128).
    journals_turns = False

    def __init__(self, config: Any, tools: Any, log: Optional[Any] = None,
                 opener: Optional[Any] = None) -> None:
        self.config = config
        self.tools = tools
        self._log = log or (lambda m: print("[%s] %s" % (self.label, m), file=sys.stderr))
        self._open = opener or urllib.request.urlopen
        self.messages: List[Dict[str, Any]] = []
        # What the history may weigh, in characters: less once the model said that it holds less.
        self.budget = HISTORY_BUDGET_CHARS
        self._told_why = False
        # Whether this turn met a refusal: a model that was told no is never pushed to act.
        self._refused = False
        # Which model answered last: another one may hold more.
        self._answered_by = ""
        # What the model thought before the calls of its last reply; and whether its provider refuses that back, or a limit
        # on the thinking, so that a request says nothing of either.
        self._thought = ""
        self._names: List[str] = []
        self._written = call_as_text.Written()
        self._plain = False
        # `_plain` was only just turned on, to see whether that was it: off again when it was not.
        self._on_trial = False
        # A server that thinks past the limit was stopped here once in this turn; the second time it is let finish.
        self._stopped_it = False
        # The files this turn was asked to make and has not; those it made; and whether a write mentioned a program.
        self._wanted: List[str] = []
        self._made: List[str] = []
        self._changed = self._changed_program = False
        self._called: List[str] = []
        # The next reply is to act: it is asked for without thinking.
        self._act_now = False
        # In this turn: whether a command that only looks would raise a card (None: the desktop was not asked yet), those that
        # were handed back for it, and in how many steps.
        self._looks_ask: Optional[bool] = None
        self._handed_back: List[str] = []
        self._look_steps = 0
        # Whether the last reply ended because the model had no room for more of it.
        self._ran_out = False
        # Whether this turn ended in the middle: a reply that was cut, no room, no more steps, round in circles.
        self.broke_off = False
        # The list a turn in flight is writing to. A turn keeps its own chat: `/new` replaces
        # `self.messages`, and an answer that ends afterwards must land in the list it began with,
        # not in the new chat's.
        self._local = threading.local()
        self._tally = turn_tally.Tally()
        self._context: Optional[str] = None
        # What the person picked for this turn (#673): a model and an effort, used only when this
        # harness talks to the desktop's model gateway, where `<account>/<model>` means something.
        self._turn_model = ""
        self._turn_effort = ""

    def log(self, message: str) -> None:
        self._log(redact(message, self.config.secrets))

    @property
    def history(self) -> List[Dict[str, Any]]:
        """The chat the turn on this thread is writing to, or the chat as it stands."""
        mine = getattr(self._local, "messages", None)
        return self.messages if mine is None else mine

    def reset(self) -> None:
        self.messages = []
        self.budget = HISTORY_BUDGET_CHARS
        self._plain = self._act_now = False

    def close(self) -> None:
        """The conversation is over: its bridge to the desktop's tools goes with it."""
        close = getattr(self.tools, "close", None)
        if close is not None:
            close()

    # ── what a harness may hook ─────────────────────────────────────────

    def user_content(self, turn: Turn, later: bool = False) -> str:
        """What the model is sent as this turn's user message; `later`: what it is in the turns after, when a hand-over is not handed over again."""
        return handed_files.before(turn, turn.text, later)

    def gateway_hosts(self) -> Tuple[str, ...]:
        """Where a turn's picked `<account>/<model>` means something."""
        return GATEWAY_HOSTS

    def request_headers(self) -> Dict[str, str]:
        """What this mind says to the gateway beside a request: nothing, unless it has something to say."""
        return {}

    def begin(self, turn: Turn, schemas: List[Dict[str, Any]]) -> None:
        """Before the first step, with the tool schemas."""

    def _wait_for_calls(self, turn: Turn) -> bool:
        """Whether a reply accompanying a tool call must stay out of the answer."""
        return False

    def _hidden(self, sentence: str) -> str:
        """The group of tools to ask for, when this refusal is of a tool that was kept off the list."""
        return ""

    def pick(self, step: int, schemas: List[Dict[str, Any]]) -> Tuple[Optional[Any],
                                                                       List[Dict[str, Any]],
                                                                       Optional[Dict[str, Any]]]:
        """Who picks this step: (decision, the schemas it is sent, tool_choice)."""
        return None, schemas, None

    def stepped(self, step: int, decision: Optional[Any], calls: List[Dict[str, str]]) -> None:
        """After a step's stream, before the call is stored. May edit `calls`."""

    def _system(self) -> str:
        raise NotImplementedError

    # ── the loop ────────────────────────────────────────────────────────

    def answer(self, turn: Turn) -> None:
        messages = self.messages
        self._local.messages = messages
        self._tally = turn_tally.Tally()
        try:
            self._answer(turn, messages)
        except BaseException:
            self._tally.end = "failed"
            raise
        finally:
            self._journal(turn)
            # A word of the loop's that nobody answered (a stop, an error) is not left for the next request to answer.
            while messages and messages[-1].get("role") == "user" and self._is_ours(messages[-1].get("content")):
                messages.pop()
            # Thinking belongs to the turn it was for: the next one, perhaps by another model, never sees it.
            self._forget_thoughts(messages)
            later = getattr(self._local, "later", None)
            if later is not None:
                # By what it is, not by which object: a history that was put back (`_stream_until_it_fits`) holds a copy of it.
                sent = dict(later[0])
                for m in reversed(messages):
                    if m == sent:
                        m["content"] = later[1]
                        break
            self._local.later = None
            # Whatever ended the turn, no call is left without its result, or the reverse.
            self._pair(messages)
            self._local.messages = None

    def fired(self) -> Dict[str, str]:
        """What this harness adds to the turn's line in the journal (`closing`, `memory`, `groups`): names, never words."""
        return {}

    def _journal(self, turn: Turn) -> None:
        """The one line of this turn: what fired in it, as names and numbers (#2128)."""
        if not self.journals_turns:
            return
        if turn.cancelled.is_set() and self._tally.end == "done":
            self._tally.end = "stopped"
        try:
            extra = self.fired()
        except Exception:
            extra = {}
        for key, word in extra.items():
            if key == "groups":
                for group in str(word).split(","):
                    if group:
                        self._tally.note("groups", group)
            else:
                self._tally.say(key, word)
        self.log(self._tally.line())

    def _answer(self, turn: Turn, messages: List[Dict[str, Any]]) -> None:
        self._context = turn.context
        self._refused = self._act_now = self._stopped_it = self.broke_off = False
        self._looks_ask, self._handed_back, self._look_steps = None, [], 0
        self._copies = 0
        self._written = call_as_text.Written()
        self._long_left = self.long_thoughts
        on_gateway = urlsplit(self.config.base_url).netloc in self.gateway_hosts()
        self._turn_model = turn.model if on_gateway else ""
        self._turn_effort = turn.effort if on_gateway else ""
        message = {"role": "user", "content": self.user_content(turn)}
        messages.append(message)
        # The same message as it reads in the turns after, kept beside it: the line of a hand-over is not searched for in the text.
        self._local.later = (message, self.user_content(turn, True)) if handed_files.line(turn.attachments) else None
        try:
            schemas = self.tools.as_openai_tools()
        except Exception as exc:
            schemas = []
            self.log("the desktop's tools are unavailable: %s" % exc)
            turn.emit("(the desktop's tool bridge is not answering, so this is a plain answer)\n\n")

        if self.closes:
            schemas = closing.with_field(schemas)
        ledger = closing.Ledger()
        self.begin(turn, schemas)

        pushes = looks = 0
        began, words, due = time.monotonic(), 0, (diligence.FIRST_STEPS, diligence.FIRST_SECONDS)
        self._wanted = orders.asked_files(turn.text) if self.diligent and schemas else []
        self._made, self._called = [], []
        self._changed = self._changed_program = False
        rounds = circles.Circles()
        for step in range(self.config.max_steps):
            if turn.cancelled.is_set():
                turn.emit(("\n\n" if turn.said_anything else "") + "(stopped.)")
                return
            self._tally.add("steps")
            decision, step_schemas, tool_choice = self.pick(step, schemas)
            content, calls = self._stream_that_fits(turn, step_schemas, tool_choice)
            self.stepped(step, decision, calls)
            finishing: set = set()
            if self.closes:
                # Before anything is stored, shown or sent: the field is the loop's, and nobody else's.
                calls, finishing = closing.take_out(calls)
            message: Dict[str, Any] = {"role": "assistant", "content": content if content or calls else NO_WORDS}
            if calls:
                message["tool_calls"] = [
                    {"id": c["id"], "type": "function",
                     "function": {"name": c["name"],
                                  # The model's own words, which can hold the key it was shown.
                                  "arguments": redact(c["arguments"], self.config.secrets)}}
                    for c in calls
                ]
            if self._thought:
                message["reasoning_content"] = self._thought
            messages.append(message)
            if not calls and call_as_text.find(content, self._names, turn.text, self._seen):
                # The model wrote its call as text: nothing of it is run or shown. Asked once more; then the person is told (#2097).
                self.log(call_as_text.LOG)
                self._tally.add("call_as_text")
                self._written.mine.append(message)
                self._written.shown = self._shown
                if self._written.asked or self._refused or turn.cancelled.is_set():
                    self._written.forget(messages)
                    said = "(stopped.)" if turn.cancelled.is_set() else redact(self._written.sentence(), self.config.secrets)
                    self.broke_off = True
                    turn.emit(("\n\n" if turn.said_anything else "") + said)
                    if not turn.cancelled.is_set():
                        messages.append({"role": "assistant", "content": said})
                    self._trim(messages)
                    return
                self._written.asked = True
                self._written.mine.append({"role": "user", "content": call_as_text.ASK})
                messages.append(self._written.mine[-1])
                continue
            if not calls:
                push = self._push(content, step, pushes) if not turn.cancelled.is_set() else ""
                self._trim(messages)
                if not push and self._worth_a_look(turn, step, looks, content):
                    looks += 1
                    found = self._second_look(turn, schemas)
                    if found and not self._refused and not turn.cancelled.is_set():
                        self._put_finding(messages, looks, found)
                        continue
                if not push:
                    if self._ran_out and not turn.cancelled.is_set():
                        self.broke_off = True
                        turn.emit(("\n\n" if turn.said_anything else "") + OUT_OF_ROOM)
                    return
                pushes += 1
                self.log("the model stopped without being done; pushed (%d)" % pushes)
                messages.append({"role": "user", "content": push})
                continue
            asked = time.monotonic()
            self._run_tools(turn, calls)
            self._written.note(calls, self._told(messages, calls))
            took, here = time.monotonic() - asked, circles.in_chat(messages[self._request_at(messages):])
            circle = rounds.step(here[:-len(calls)], here[-len(calls):], took)
            if self._copies >= MOST_COPIES:
                self.broke_off = True
                turn.emit(("\n\n" if turn.said_anything else "") + NOT_WHOLE_ENDS % self._copies)
                return
            if circle == "end" and not turn.cancelled.is_set():
                self.log("going round in circles, ended at step %d" % (step + 1))
                self._tally.note("circles", "end")
                self.broke_off = True
                turn.emit(("\n\n" if turn.said_anything else "") + circles.ENDS % rounds.steps)
                return
            self._note_what_it_made(calls)
            asked_to_go_on = len(messages)
            seconds = time.monotonic() - began
            if circle == "say" and not turn.cancelled.is_set():
                self.log("going round in circles, told at step %d" % (step + 1))
                self._tally.note("circles", "say")
                messages.append({"role": "user", "content": rounds.word(any(no_of(a) for a in rounds.answers), self._refused)})
            elif (self._wanted and diligence.works_with_files(self._called) and not self._refused and not turn.cancelled.is_set()
                    and words < diligence.MOST_WORDS and (step + 1 >= due[0] or seconds >= due[1])):
                words, due = words + 1, (step + 1 + diligence.AGAIN_STEPS, seconds + diligence.AGAIN_SECONDS)
                self.log("nothing of what was asked for is there yet, at step %d" % (step + 1))
                messages.append({"role": "user", "content": diligence.nothing_yet(self._wanted, step + 1, seconds)})
            if self.closes and self._closed(turn, messages, calls, finishing, ledger, len(messages) == asked_to_go_on and not circle):
                return
            self._trim(messages)

        self.broke_off = True
        turn.emit(("\n\n" if turn.said_anything else "")
                  + "(stopped after %d steps without finishing. Ask again, more narrowly, or "
                    "say /new to start over.)" % self.config.max_steps)

    def _closed(self, turn: Turn, messages: List[Dict[str, Any]], calls: List[Dict[str, str]], finishing: set,
                ledger: "closing.Ledger", pending_nothing: bool) -> bool:
        """The turn ends here when the model said that this act finishes the request and `closing` agrees (#2066): with the desktop's own
        line, made from the answer, as the assistant's message after the tool's result. One line in the log either way."""
        told = self._told(messages, calls)
        clear = (pending_nothing and not self._ran_out and not turn.cancelled.is_set() and not (self._wanted or self._made or self._changed)
                 and not self._copies)
        outcome = closing.close(calls, told, finishing, ledger, words=turn.text, clear=clear, refused=self._refused)
        self.log(outcome.log())
        self._tally.say("closing", outcome.word())
        if not outcome.text:
            return False
        text = redact(outcome.text, self.config.secrets)
        turn.emit(("\n\n" if turn.said_anything else "") + text)
        messages.append({"role": "assistant", "content": text})
        self._trim(messages)
        return True

    @staticmethod
    def _told(messages: List[Dict[str, Any]], calls: List[Dict[str, str]]) -> Dict[str, str]:
        """What each of these calls was told."""
        ids = {c["id"] for c in calls}
        return {m["tool_call_id"]: str(m.get("content")) for m in messages if m.get("role") == "tool" and m.get("tool_call_id") in ids}

    def _seen(self) -> call_quoted.Seen:
        """What the chat holds that a block may be quoted from: a page's or a mail's, a note's or the person's, and not the model's."""
        chat = self.history
        at = self._request_at(chat)
        tools = [(i, str(m.get("content"))) for i, m in enumerate(chat) if m.get("role") == "tool"]
        said = [str(m.get("content")) for m in chat if m.get("role") == "user" and not self._is_ours(m.get("content"))]
        return call_quoted.Seen([t for i, t in tools if i >= at], [t for i, t in tools if i < at], said)

    def _push(self, content: str, step: int, pushes: int) -> str:
        """What to say to a model that ended its reply without a call, when it is not done; "" when it is."""
        push = self._push_text(content, step, pushes)
        if push:
            named = [n for text, n in ((ANSWER_NOW, "answer_now"), (GO_ON, "go_on"), (THOUGHT_ENOUGH, "thought_enough"),
                                       (THOUGHT_TOO_LONG, "thought_too_long"), (diligence.UNTRIED, "untried"),
                                       (SAID_NOT_DONE, "said_not_done"), (diligence.NEVER_MADE, "never_made")) if push.startswith(text)]
            self._tally.note("pushes", named[0] if named else "other")
        return push

    def _push_text(self, content: str, step: int, pushes: int) -> str:
        if pushes >= MAX_PUSHES:
            return ""
        if self._ran_out:
            if self._refused:
                return ANSWER_NOW
            if len(content.strip()) > 200:
                return GO_ON
            self._act_now = bool(self.thinks_at_most) and not self._plain
            return THOUGHT_ENOUGH if self._thought else THOUGHT_TOO_LONG
        # Only after it did something: an answer to a question may well end in "let me read you the first line:". And
        # never after a no, or beside a question to the person.
        if self.diligent and diligence.works_with_files(self._called) and not self._refused and not diligence.leaves_it_open(content):
            said = [str(m.get("content")) for m in self.history if m.get("role") == "user"]
            if (not diligence.waits(content) and self._wanted and not any(s.startswith(diligence.NEVER_MADE) for s in said)
                    and not diligence.has_spoken_of(self._wanted, content)):
                return diligence.never_made(self._wanted)
            if (self._made or self._changed) and diligence.says_untried(content) and diligence.UNTRIED not in said:
                return diligence.UNTRIED
        end = content.strip()[-400:]
        if (step and not self._refused and _ANNOUNCES.search(end) and not _WAITS.search(end)
                and not any(m.get("content") == SAID_NOT_DONE for m in self.history[-2:])):
            return SAID_NOT_DONE
        return ""

    # ── care (`diligence`) ──────────────────────────────────────────────

    def _note_what_it_made(self, calls: List[Dict[str, str]]) -> None:
        if not self.diligent:
            return
        for c in calls:
            self._called.append(c["name"])
            told = next((str(m["content"]) for m in reversed(self.history) if m.get("tool_call_id") == c["id"]), "")
            # As the conversation holds them: without a key the model may have been shown.
            arguments = redact(c["arguments"], self.config.secrets)
            if told.startswith(("failed:", "refused:", "not run")) or no_of(told):
                continue            # nothing came of it (a command that ended badly may still have written)
            if diligence.makes(arguments, self._wanted):
                self._made, self._wanted = self._made + self._wanted, []
            elif self._wanted:
                there = diligence.there_before(self._wanted, arguments, told) + diligence.was_read(self._wanted, arguments, told)
                self._wanted = [n for n in self._wanted if n not in there]
            if diligence.changes_files(c["name"], arguments):
                self._changed = True
                if self.looks_twice and not self._changed_program:
                    self._changed_program = diligence.is_a_program(arguments)

    def _worth_a_look(self, turn: Turn, step: int, looks: int, content: str) -> bool:
        """Finished work that made or changed files, of several steps or a program, with nobody's no in it and nothing that waits for
        the person. (Of 96 bench runs 13 finished without a look, for a program written in two steps or a polite last sentence.)"""
        return (self.looks_twice and looks < 2 and bool(self._changed or self._made)
                and (step >= 3 or self._changed_program or any(diligence.is_a_program(n) for n in self._made))
                and not self._refused and not self._ran_out and not turn.cancelled.is_set() and not diligence.leaves_it_open(content))

    def _second_look(self, turn: Turn, schemas: List[Dict[str, Any]]) -> str:
        """What the same model finds wrong when it knows only the request; "" for nothing. It has the same tools, and every
        gate of theirs; its chat is its own and is gone afterwards."""
        aside, chat, thinks, copies = Aside(turn), self._local.messages, self.thinks_at_most, self._copies
        # The request as the working chat had it, then what is asked now; the files as a tool's result, for a name is data.
        answered_by = self._answered_by
        own: List[Dict[str, Any]] = [{"role": "user", "content": chat[self._request_at(chat)]["content"]},
                                     {"role": "user", "content": diligence.LOOK}]
        files = diligence.touched(self._made)
        if files:
            own += [{"role": "assistant", "content": "", "tool_calls": [{"id": "files_touched", "type": "function",
                                                                          "function": {"name": "files_touched", "arguments": "{}"}}]},
                    {"role": "tool", "tool_call_id": "files_touched", "name": "files_touched",
                     "content": redact(json.dumps(files, ensure_ascii=False), self.config.secrets)}]
        self.log("a second look at the finished work")
        self._local.messages, content = own, ""
        self.thinks_at_most = min(thinks, diligence.LOOK_THINKS)
        try:
            for step in range(diligence.LOOK_STEPS):
                if turn.cancelled.is_set():
                    content = ""
                    break
                last = step == diligence.LOOK_STEPS - 1
                self._act_now = self._act_now or last
                content, calls = self._stream_that_fits(aside, [] if last else schemas, None)
                message: Dict[str, Any] = {"role": "assistant", "content": content or NO_WORDS}
                if calls:
                    message["content"] = content
                    message["tool_calls"] = [{"id": c["id"], "type": "function", "function": {
                        "name": c["name"], "arguments": redact(c["arguments"], self.config.secrets)}} for c in calls]
                if self._thought:
                    message["reasoning_content"] = self._thought
                own.append(message)
                if turn.cancelled.is_set() or not calls:
                    break
                for call in calls:
                    # One at a time: after a no, or a stop, nothing more of it runs.
                    self._run_tools(aside, [call])
                    if self._refused or turn.cancelled.is_set():
                        break
                if self._refused or turn.cancelled.is_set():
                    content = ""
                    break
                if step == diligence.LOOK_STEPS - 2:
                    own.append({"role": "user", "content": diligence.LAST_TRIAL})
                self._trim(own)
        except ProviderError as exc:
            self.log("the second look ended early: %s" % exc)
            content = ""
        finally:
            self._local.messages, self.thinks_at_most, self._copies = chat, thinks, copies
            self._ran_out = self._act_now = False
            self._thought = ""
            if self._answered_by != answered_by:
                self._forget_thoughts(chat)         # they are another model's now
        if self._refused:
            # A no holds for the whole request, whoever asked: it stays in the working chat, and nothing more is pressed.
            noes = [line for a, b in self._exchanges(own, 0) for line in self._refusals(own[a:b])]
            self._keep_refusals(chat, self._request_at(chat), noes)
            self.log("the second look met a no; it ends")
            return ""
        found = redact(diligence.finding(content), self.config.secrets)
        self.log("the second look: %s" % ("it found something" if found else "it holds"))
        return found

    @staticmethod
    def _put_finding(messages: List[Dict[str, Any]], number: int, found: str) -> None:
        """As a tool's result, which is a report and no instruction: it can hold what the trials printed."""
        call_id = "second_look_%d_%d" % (len(messages), number)
        messages[-1]["tool_calls"] = [{"id": call_id, "type": "function", "function": {"name": "second_look", "arguments": "{}"}}]
        messages.append({"role": "tool", "tool_call_id": call_id, "name": "second_look", "content": (
            "Someone who did not see the work tried the finished thing:\n" + found + "\nSee whether that is right. If it is, mend it and try "
            "it again; if it is not, say in a sentence why, and end.")})

    def _run_tools(self, turn: Turn, calls: List[Dict[str, str]]) -> None:
        messages = self.history
        copied = ran = False
        free = self._free_looks(turn, calls)
        for call in calls:
            try:
                args = json.loads(call["arguments"]) if call["arguments"].strip() else {}
                if not isinstance(args, dict):
                    raise ValueError("arguments must be a JSON object")
                if _too_deep(args):
                    raise ValueError("arguments nested too deeply")
            except (ValueError, RecursionError) as exc:
                # The model's own output was malformed. Told plainly, in the tool result, so the
                # next step can fix it — this is not a desktop failure and must not read like one.
                why = "nested too deeply" if isinstance(exc, RecursionError) else exc
                messages.append({
                    "role": "tool", "tool_call_id": call["id"], "name": call["name"],
                    "content": "the arguments were not valid JSON (%s); send them again as a "
                               "JSON object" % why,
                })
                # A card, so the pane shows a call that was asked for and never ran; no trail
                # line, because nothing touched the desktop.
                turn.tool_start(call["id"], call["name"], "",
                                {"arguments": redact(call["arguments"][:4000], self.config.secrets)},
                                trail=False)
                turn.tool_end(call["id"], False, "not run: the arguments were not valid JSON")
                continue
            if self._holds_a_note(args, turn):
                copied = True
                messages.append({"role": "tool", "tool_call_id": call["id"], "name": call["name"], "content": BREAKS_OFF})
                turn.tool_start(call["id"], call["name"], "", args, trail=False)
                turn.tool_end(call["id"], False, "not run: its text was not whole")
                continue
            if call["name"] == "run_command" and args.get("command") in free:
                messages.append({"role": "tool", "tool_call_id": call["id"], "name": call["name"], "content": free_looks.HANDED_BACK})
                turn.tool_start(call["id"], call["name"], "", args, trail=False)
                turn.tool_end(call["id"], False, "not run: looking needs no command")
                continue
            # The trail line and the card. The line names what was touched; the card holds the
            # arguments whole, a click away in the agent's own pane.
            turn.tool_start(call["id"], call["name"], tool_target(call["name"], args), args)
            if turn.cancelled.is_set():
                messages.append({
                    "role": "tool", "tool_call_id": call["id"], "name": call["name"],
                    "content": "not run: the person said /stop",
                })
                turn.tool_end(call["id"], False, "not run: stopped")
                continue
            ran = True
            text, is_error = self.tools.call(call["name"], args)
            messages.append(self._result(call["id"], call["name"], text, is_error))
            self._refused = self._refused or bool(no_of(messages[-1]["content"]))
            self._settle(turn, call["id"], text, is_error)
        self._copies = 0 if ran else self._copies + copied

    def _free_looks(self, turn: Turn, calls: List[Dict[str, str]]) -> List[str]:
        """The commands of this step that only look, would raise a card, and were not handed back before: they do not run now.
        None when the desktop cannot say."""
        asks = getattr(self.tools, "asks_first", None)
        if not self.looks_free or asks is None or self._looks_ask is False or self._look_steps >= free_looks.STEPS or turn.cancelled.is_set():
            return []
        found: List[str] = []
        for call in calls:
            try:
                args = json.loads(call["arguments"])
            except (ValueError, RecursionError):
                continue
            command = args.get("command") if isinstance(args, dict) and call["name"] == "run_command" else None
            if free_looks.only_looks(command) and command not in self._handed_back:
                if self._looks_ask is None:
                    self._looks_ask = asks("run_command", args) is True
                    if not self._looks_ask:
                        return []
                found.append(command)
        self._look_steps += bool(found)
        self._handed_back += found
        self._tally.add("free_looks", len(found))
        return found

    def _holds_a_note(self, args: Dict[str, Any], turn: Turn) -> bool:
        """Is a note of ours for a shortened text in this call, and not one the person wrote in this chat?"""
        notes = [_plain(m.group(0)) for m in _NOT_WHOLE.finditer(json.dumps(args, ensure_ascii=False))]
        if not notes:
            return False
        theirs = _plain(" ".join([turn.text] + [str(m.get("content")) for m in self.messages
                                                if m.get("role") == "user" and not self._is_ours(m.get("content"))]))
        return any(note not in theirs for note in notes)

    def _settle(self, turn: Turn, call_id: str, text: str, is_error: bool) -> None:
        """A call's result into its card, and the card settled. Redacted like everything else."""
        text = redact(text, self.config.secrets)
        turn.tool_output(call_id, text)
        # A refusal is an answer, and still not the thing done: the card says ✗ and why.
        refused = text.lstrip().startswith("REFUSED")
        turn.tool_end(call_id, not (is_error or refused), summary_line(text))

    def _result(self, call_id: str, name: str, text: str, is_error: bool) -> Dict[str, Any]:
        """One tool result as the conversation stores it: redacted, capped, marked if it failed."""
        text = redact(text, self.config.secrets)
        text = capped(name, text)
        return {"role": "tool", "tool_call_id": call_id, "name": name,
                "content": ("failed: " + text) if is_error else text}

    @staticmethod
    def _forget_thoughts(messages: List[Dict[str, Any]]) -> bool:
        """Takes the thinking out of these messages. Whether there was any."""
        return any([m.pop("reasoning_content", None) is not None for m in messages])

    # ── one request ─────────────────────────────────────────────────────

    def _payload(self, schemas: List[Dict[str, Any]],
                 tool_choice: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
        body: Dict[str, Any] = {
            "model": self._turn_model or self.config.model,
            "messages": [{"role": "system", "content": self._system()}] + self.history,
            "stream": True,
        }
        if self._turn_effort:
            # The gateway turns it into the provider's own knob.
            body["effort"] = self._turn_effort
        if schemas:
            body["tools"] = schemas
        if schemas and tool_choice:
            body["tool_choice"] = tool_choice
        if self.config.include_usage:
            body["stream_options"] = {"include_usage": True}
        longest = getattr(self.config, "max_reply_tokens", None)
        if longest:
            body["max_tokens"] = longest
        if self.config.temperature is not None:
            body["temperature"] = self.config.temperature
        if self._act_now and not self._plain:
            body["chat_template_kwargs"] = {"enable_thinking": False}
        elif self.thinks_at_most and not self._plain:
            body["thinking_budget_tokens"] = self._may_think()
        return body

    def _may_think(self) -> int:
        """Tokens this reply may think, where there is a limit at all."""
        if not self.long_thoughts:
            return self.thinks_at_most
        return min(self.thinks_at_most, SHORT_THOUGHT + max(0, self._long_left))

    def _stream_that_fits(self, turn: Turn, schemas: List[Dict[str, Any]],
                          tool_choice: Optional[Dict[str, Any]] = None) -> Tuple[str, List[Dict[str, str]]]:
        """`_stream`, and when the model says that it holds less than this, again with less of the history."""
        try:
            for again in range(UNREADABLE, -1, -1):
                try:
                    return self._stream_until_it_fits(turn, schemas, tool_choice)
                except Unreadable as bad:
                    self.log("the provider would not take the model's call; asked again" if again else
                             "the provider would not take the model's call")        # never its words: they can hold the call
                    if turn.cancelled.is_set():
                        return "", []
                    if not again or bad.said.strip():       # words that were shown are not shown twice
                        raise ProviderError(UNREADABLE_WORDS) from None
                    self._tally.add("retries")
            raise AssertionError("unreachable")
        except ProviderError:
            if self._on_trial:
                self._plain = self._on_trial = False        # that was not it
            raise

    def _stream_until_it_fits(self, turn: Turn, schemas: List[Dict[str, Any]],
                              tool_choice: Optional[Dict[str, Any]] = None) -> Tuple[str, List[Dict[str, str]]]:
        waits, whole, before = list(WAITS), self.budget, None
        for left in range(SHRINKS + len(WAITS), -1, -1):
            try:
                return self._stream(turn, schemas, tool_choice)
            except Busy as busy:
                if not waits or turn.cancelled.wait(waits.pop(0)):
                    raise
                self._tally.add("retries")
                if not waits and busy.broke and not self._plain:
                    # The last try: a server can also break on the thinking it was sent back, or on a limit to it.
                    self._forget_thoughts(self.history)
                    self._plain = self._on_trial = True
            except TooLong:
                messages = self.history
                weighed = sum(len(json.dumps(m)) for m in messages)
                before = copy.deepcopy(messages) if before is None else before
                self.budget = max(LEAST_BUDGET_CHARS, int(min(self.budget, weighed) * SHRINK))
                self._trim(messages)
                smaller = sum(len(json.dumps(m)) for m in messages) < weighed
                # When nothing else gave way, the thinking does, the newest too.
                if not left or not (smaller or self._forget_thoughts(messages)):
                    self.budget, messages[:] = whole, before        # it was not the history: the chat keeps its memory
                    raise
                self.log("the model holds less than it was sent; the history is kept under %d characters now" % self.budget)
                self._tally.add("retries")
                if turn.cancelled.is_set():
                    return "", []
        raise AssertionError("unreachable")

    def _stream(self, turn: Turn, schemas: List[Dict[str, Any]],
                tool_choice: Optional[Dict[str, Any]] = None) -> Tuple[str, List[Dict[str, str]]]:
        """One model turn. Returns (text said, tool calls asked for)."""
        data = json.dumps(self._payload(schemas, tool_choice)).encode("utf-8")
        self._names = [(s.get("function") or {}).get("name") for s in schemas]
        headers = {"Content-Type": "application/json", "Accept": "text/event-stream",
                   "User-Agent": "yantrik-%s/1.0" % self.label}
        headers.update(self.request_headers())
        if self.config.api_key:
            headers["Authorization"] = "Bearer %s" % self.config.api_key
        request = urllib.request.Request(self.config.endpoint, data=data, headers=headers,
                                         method="POST")

        try:
            response = self._open(request, timeout=self.config.request_timeout)
        except urllib.error.HTTPError as exc:
            sentence = self._http_sentence(exc)
            if exc.code in (400, 413) and _TOO_LONG.search(sentence):
                raise TooLong(sentence) from None
            if exc.code == 400 and self._hidden(sentence):
                raise HiddenTool(sentence, self._hidden(sentence)) from None
            if exc.code == 400 and re.search(r"tool call validation failed|tool_use_failed", sentence, re.I):
                raise Unreadable(sentence) from None
            if exc.code in (400, 422) and not self._plain and (
                    self._forget_thoughts(self.history) or self.thinks_at_most or self._act_now):
                if turn.cancelled.is_set():
                    return "", []
                # Not every provider takes its model's thinking back, or a limit to it. If that was it, this chat goes on
                # without either.
                self.log("asked again without a word about the model's thinking")
                self._tally.add("retries")
                self._plain = self._on_trial = True
                return self._stream(turn, schemas, tool_choice)
            if exc.code in BUSY and not self._told_why:
                busy = Busy(sentence)
                busy.broke = exc.code == 500
                raise busy from None
            raise ProviderError(sentence) from None
        except urllib.error.URLError as exc:
            raise ProviderError(redact(
                "could not reach %s: %s. Check the machine is online and that base_url in %s is "
                "right." % (shown_host(self.config.host, self.gateway_hosts()), exc.reason, self.config.source),
                self.config.secrets)) from None
        except _socket.timeout:
            raise ProviderError("%s did not answer within %ds." % (
                shown_host(self.config.host, self.gateway_hosts()), int(self.config.request_timeout))) from None

        self._on_trial = False          # it was taken: if going without was tried, that was it
        content = ""
        wait_for_calls = bool(schemas) and self._wait_for_calls(turn)
        hold = call_as_text.Hold(lambda text: call_as_text.find(text, self._names, turn.text, self._seen), asked=call_as_text.asked_for(turn.text),
                               shown_before=self._written.shown)
        thoughts: List[str] = []
        self._thought, self._act_now, enough = "", False, False
        pending: Dict[Any, Dict[str, str]] = {}
        order: List[Any] = []
        usage: Optional[Dict[str, Any]] = None
        model = self.config.model
        # Why this reply did not arrive whole, if it did not: nothing it asked for is run.
        cut = ""
        finished = False
        by_length = False
        received = 0
        span = turn_tally.Span()
        try:
            for raw in _lines(response):
                if turn.cancelled.is_set():
                    break
                received += len(raw)
                if received > MAX_STREAM_BYTES:
                    cut = "longer than the limit"
                    break
                line = raw.decode("utf-8", "replace").strip() if isinstance(raw, bytes) else str(raw).strip()
                if not line or line.startswith(":"):
                    continue  # an SSE comment is a keep-alive
                if not line.startswith("data:"):
                    continue
                payload = line[5:].strip()
                if payload == "[DONE]":
                    finished = True
                    break
                try:
                    event = json.loads(payload)
                except (ValueError, RecursionError):
                    continue
                if not isinstance(event, dict):
                    continue
                if event.get("error"):
                    err = event["error"]
                    message = err.get("message") if isinstance(err, dict) else str(err)
                    if self._hidden(str(message)):
                        raise HiddenTool(str(message)[:300], self._hidden(str(message)), content)
                    if _UNREADABLE.search(str(message)) or (isinstance(err, dict) and err.get("code") == "tool_use_failed"):
                        raise Unreadable(redact(str(message)[:300], self.config.secrets), content)
                    raise ProviderError(redact("%s reported: %s" % (self.config.host, message),
                                               self.config.secrets))
                if isinstance(event.get("usage"), dict):
                    # The last chunk of a stream asked for it with include_usage; some servers
                    # send it anyway.
                    usage = event["usage"]
                if event.get("model"):
                    model = str(event["model"])
                for choice in (event.get("choices") or []):
                    if not isinstance(choice, dict):
                        continue
                    if choice.get("finish_reason"):
                        finished = True
                        by_length = choice.get("finish_reason") == "length"
                    delta = choice.get("delta") or {}
                    # Reasoning is the model talking to itself. It is not the answer, and in the
                    # text it reads as the mind rambling — so it goes beside the answer as a
                    # `thinking` event, which the pane folds away. `reasoning_content` is
                    # DeepSeek's field name for it, and the one a model at home reads it back from.
                    thought = delta.get("reasoning_content")
                    if thought:
                        span.tick("think")
                        turn.thinking(redact(thought, self.config.secrets))
                        thoughts.append(str(thought))
                        # A server that does not know the limit thinks on: this many characters are past it for certain, also
                        # when it is a short one and the words are long, or rows of dashes.
                        # Once in a turn: a provider that cannot be limited is let think, or it would never come to an answer.
                        enough = bool(self.thinks_at_most) and not self._plain and not self._stopped_it and not content \
                            and not order and sum(map(len, thoughts)) > 5 * self._may_think() + 3_000
                    piece = delta.get("content")
                    if piece:
                        span.tick("write")
                        # Redacted before it is shown AND before it is stored: a model that
                        # echoes the Authorization header back would otherwise put the key in
                        # the history and send it on to every later request and any log of it.
                        piece = redact(piece, self.config.secrets)
                        room = MAX_REPLY_CHARS - len(content)
                        if len(piece) > room:
                            piece, cut = piece[:max(room, 0)], "longer than the limit"
                        if piece:
                            content += piece
                            # A reply that begins like code is not shown before it is clear that it is no call (#2097).
                            piece = hold.feed(piece)
                            if piece and not wait_for_calls:
                                turn.emit(piece)
                    for call in (delta.get("tool_calls") or []):
                        span.tick("write")
                        index = call.get("index", len(order))
                        if index not in pending:
                            pending[index] = {"id": "", "name": "", "arguments": ""}
                            order.append(index)
                        slot = pending[index]
                        slot["id"] = _accrete(slot["id"], str(call.get("id") or ""))
                        fn = call.get("function") or {}
                        slot["name"] = _accrete(slot["name"], str(fn.get("name") or ""))
                        slot["arguments"] += str(fn.get("arguments") or "")
                        if len(slot["arguments"]) > MAX_ARGS_CHARS:
                            cut = "longer than the limit"
                if enough:
                    finished = by_length = self._stopped_it = True
                if cut or enough:
                    break
        except ValueError:
            cut = "longer than the limit"
        except (OSError, http.client.HTTPException) as exc:
            # The connection went in the middle of the reply (a reset, a timeout, a short read).
            cut = "cut off"
            self.log("the stream from %s ended early: %s" % (self.config.host, type(exc).__name__))
        finally:
            self._tally.timed(span)
            try:
                response.close()
            except Exception:
                pass

        left = hold.end(content)
        self._shown = hold.shown
        if wait_for_calls:
            # A provider may send the prose before the first tool delta.
            # Keep the tool trace, but do not put its prediction in chat or history.
            if pending or cut or turn.cancelled.is_set():
                content = self._shown = ""
            left = self._shown
        if left:
            turn.emit(left)
        if self._answered_by and model != self._answered_by:
            self.budget = HISTORY_BUDGET_CHARS
            self._forget_thoughts(self.history)         # they were another model's, and so was a refusal of them
            self._plain = False
        self._answered_by = model
        if usage is not None:
            turn.usage(model=model, input_tokens=_tokens(usage.get("prompt_tokens")),
                       output_tokens=_tokens(usage.get("completion_tokens")))

        calls: List[Dict[str, str]] = []
        for position, index in enumerate(order):
            slot = pending[index]
            if not slot["name"]:
                continue  # a tool call with no name is nothing we can run
            slot["id"] = slot["id"] or "call_%d_%d" % (len(self.history), position)
            calls.append(slot)
        # A call whose reply did not finish is not a call: its arguments may be a part of them, or
        # none, and `{}` is not what the model meant. Nothing of it runs.
        if calls and not cut and not finished and not turn.cancelled.is_set():
            cut = "cut off"
        if not finished:
            self.broke_off = True       # the connection went without a word: what came may be a part
        self._long_left -= max(0, _about_tokens("".join(thoughts)) - SHORT_THOUGHT)
        self._ran_out = by_length and not cut
        if self.keeps_thoughts and not self._plain and not cut and (calls or self._ran_out):
            # Whole before it is redacted: a key can come in two pieces.
            self._thought = _end_of(redact("".join(thoughts), self.config.secrets))
        if self._ran_out:
            if calls:       # the last one's arguments are a part of them
                self.log("a reply ran out of room while it asked for %d tool call(s); none was run" % len(calls))
            return content, []
        if cut:
            if calls:
                self.log("a reply %s while it asked for %d tool call(s); none was run" % (cut, len(calls)))
            calls = []
            self.broke_off = True
            turn.emit(("\n\n" if turn.said_anything else "")
                      + "(the reply was %s, so what it asked for was not done. Ask again.)" % cut)
        return content, calls

    def _http_sentence(self, exc: urllib.error.HTTPError) -> str:
        """An HTTP failure as something the person can do something about."""
        try:
            body = exc.read(2000).decode("utf-8", "replace")
        except Exception:
            body = ""
        host, where, model = self.config.host, self.config.source, self.config.model
        code = exc.code
        on_gateway = host in self.gateway_hosts()
        host = shown_host(host, self.gateway_hosts())
        said = _gateway_sentence(body, code, (exc.headers or {}).get("x-yantrik-answered-by") or "") if on_gateway else None
        # The gateway already waited, or knows that waiting does not help: it is not asked again. A service that does not answer may be
        # there in a moment, so it is; being offline is not over that soon.
        self._told_why = (bool(said) and not _may_answer_soon(body)) or (on_gateway and code == 429)
        if said:
            # The gateway's own plain sentence (this machine is offline, a day is spent, ...): said as it is.
            return redact(said, self.config.secrets)
        if on_gateway and code in GATEWAY_WORDS:
            account = model.split("/", 1)[0] if "/" in model else "The model's account"
            sentence = GATEWAY_WORDS[code] % {"account": account, "model": model}
        elif code == 401:
            sentence = ("%s rejected the key (401). Check the key in %s — and that it is a key "
                        "for %s, not for another provider." % (host, where, host))
        elif code == 402:
            sentence = ("%s says this account cannot be billed (402): out of credit, or no "
                        "payment method on it." % host)
        elif code == 403:
            sentence = ("%s refused this request (403). The key may not be allowed to use %s."
                        % (host, model))
        elif code == 404:
            sentence = ("%s has no chat-completions endpoint at %s (404). base_url in %s should "
                        "be the API root — for most providers that ends in /v1."
                        % (host, self.config.endpoint, where))
        elif code == 429:
            sentence = ("%s is rate-limiting this key (429). Wait a few seconds and ask again; "
                        "if it keeps happening the account is over its quota." % host)
        elif 500 <= code < 600 and on_gateway:
            # The gateway cannot tell whose side it was, and a person has no use for its address.
            sentence = ("%s had a problem (%d). Try again in a moment." % (host, code))
        elif 500 <= code < 600:
            sentence = ("%s had a server error (%d). That is the provider's side, not this "
                        "machine's — try again in a moment." % (host, code))
        else:
            snippet = " ".join(body.split())[:300]
            sentence = "%s refused the request (%d)%s" % (host, code, (": " + snippet) if snippet else ".")
        # The body is the classic place a key comes back: providers echo the Authorization header
        # in a debug field. Redacted whether or not it looks like it needs it.
        return redact(sentence, self.config.secrets)

    # ── history ─────────────────────────────────────────────────────────

    @staticmethod
    def _request_at(messages: List[Dict[str, Any]]) -> int:
        """Where this turn begins: the person's message, the last user message that is none of the loop's own."""
        for i in range(len(messages) - 1, -1, -1):
            said = messages[i].get("content")
            if messages[i].get("role") == "user" and not str(said).startswith(STILL_NO) and not PlainLoop._is_ours(said):
                return i
        return 0

    @staticmethod
    def _is_ours(said: Any) -> bool:
        """A word the loop put in itself, and that a reply is to answer."""
        return said in PUSHES or said == call_as_text.ASK or str(said).startswith(diligence.STARTS + (circles.TOLD,))

    def _trim(self, messages: Optional[List[Dict[str, Any]]] = None) -> None:
        """Keep the history within its budget without ever losing what the person asked.

        In this order, each only while the history is over budget: whole earlier turns, oldest
        first; then the text of the oldest tool results of this turn, which are shortened where
        they stand, so a call keeps its result; then whole exchanges of this turn (a call with all
        its results), oldest first, never the last one. The current turn's user message stays
        throughout, and so does the pairing: a history that starts mid-tool-call, or holds a call
        with no result, is rejected by the API and turns a long turn into a hard failure.
        """
        messages = self.history if messages is None else messages

        def size() -> int:
            return sum(len(json.dumps(m)) for m in messages)

        def current() -> int:
            return self._request_at(messages)

        # 1. Earlier turns, whole.
        while size() > self.budget:
            start = current()
            if start == 0:
                break
            end = next((i for i in range(1, start + 1) if messages[i].get("role") == "user"), start)
            del messages[:end]
            self._tally.add("trims")

        # The kept thinking, oldest first: it never takes the room of the results it was about. Over its share it goes down
        # to half of that, for the reason below.
        if size() > self.budget:
            thinking = [m for m in messages if m.get("reasoning_content")]
            taken = sum(len(json.dumps(m["reasoning_content"])) for m in thinking)
            if taken > self.budget * THOUGHTS_SHARE:
                for m in thinking:
                    if taken <= self.budget * THOUGHTS_SHARE / 2:
                        break
                    taken -= len(json.dumps(m.pop("reasoning_content")))

        # Any change near the start makes the model read the whole request again, so one cut makes room for several steps
        # (#1956: at the limit nearly every step was read from its beginning). Whatever the budget is by now, and for whole
        # exchanges too: the longest turns are the ones a model's own limit has shrunk, and are made of small results.
        target = self.budget
        if self.trim_headroom and size() > self.budget:
            roomy, steps = int(self.budget * (1 - self.trim_headroom)), self._exchanges(messages, current())
            # What no cut can take: the request, and the newest step. Where that alone is more, a deeper cut would lose
            # every other step and still not get there.
            stays = sum(len(json.dumps(m)) for m in messages[:steps[0][0]] + messages[steps[-1][0]:]) if steps else 0
            if stays <= roomy:
                target = roomy

        # 2. This turn's old tool results, shortened in place.
        if size() > self.budget:
            exchanges = self._exchanges(messages, current())
            for first, last in exchanges[:-1]:
                for m in messages[first + 1:last]:
                    if m.get("role") == "tool" and len(m.get("content") or "") > (GIST_CHARS if self.leaves_gist else SHRUNK) and not no_of(m["content"]):
                        m["content"] = (_gist(m["content"]) if self.leaves_gist else
                                        "(cut to make room: %d characters of an earlier result)" % len(m["content"]))
                        self._tally.add("gists" if self.leaves_gist else "trims")
                if self.leaves_gist:
                    for call in messages[first].get("tool_calls") or []:
                        call["function"]["arguments"] = _shorter_call(call["function"]["arguments"])
                if size() <= target:
                    return

        # 3. This turn's old exchanges, whole, but the last: only when shorter results were not enough.
        if size() <= self.budget:
            return
        while size() > target:
            exchanges = self._exchanges(messages, current())
            if len(exchanges) < 2:
                break
            first, last = exchanges[0]
            refusals = self._refusals(messages[first:last])
            del messages[first:last]
            self._tally.add("trims")
            if refusals:
                self._keep_refusals(messages, current(), refusals)

    @staticmethod
    def _refusals(exchange: List[Dict[str, Any]]) -> List[str]:
        """The noes of one exchange that stay, a line each: which action, and whose no. Never the arguments or the
        answer's text, which can hold words of a page or a mail: under the desktop's mark they would count as its own."""
        asked = {c["id"]: c["function"] for c in exchange[0].get("tool_calls") or []}
        found = []
        for m in exchange[1:]:
            whose = no_of(m.get("content"))
            if whose:
                try:
                    args = json.loads(asked[m.get("tool_call_id")]["arguments"])
                except (KeyError, ValueError, RecursionError):
                    args = {}
                named = [str(args.get(k) or "") for k in ("app", "action")] if isinstance(args, dict) else []
                act = ".".join(n for n in named if re.fullmatch(r"[A-Za-z0-9_.#-]{1,60}", n))
                found.append("- %s: %s" % (" ".join(x for x in (str(m.get("name") or "a tool")[:60], act) if x), whose))
        return found

    @staticmethod
    def _keep_refusals(messages: List[Dict[str, Any]], request: int, lines: List[str]) -> None:
        """One message right after the person's request holds them: every no of the person, and the newest of the rules."""
        at = request + 1
        kept: List[str] = []
        if at < len(messages) and messages[at].get("role") == "user" and str(messages[at].get("content")).startswith(STILL_NO):
            kept = messages[at]["content"].split("\n")[1:]
            del messages[at]
        kept = list(dict.fromkeys(kept + lines))
        theirs = [k for k in kept if k.endswith(PERSON_NO)]
        rules = [k for k in kept if not k.endswith(PERSON_NO)][-MOST_RULES:]
        messages.insert(at, {"role": "user", "content": "\n".join([STILL_NO] + theirs + rules)})

    @staticmethod
    def _exchanges(messages: List[Dict[str, Any]], start: int) -> List[Tuple[int, int]]:
        """(first, end) of each assistant message after the turn's user message, with the tool
        results that follow it."""
        found: List[Tuple[int, int]] = []
        i = start + 1
        while i < len(messages):
            if messages[i].get("role") == "assistant":
                j = i + 1
                while j < len(messages) and messages[j].get("role") == "tool":
                    j += 1
                found.append((i, j))
                i = j
            else:
                i += 1
        return found

    @staticmethod
    def _pair(messages: List[Dict[str, Any]]) -> None:
        """No call without its result, no result without its call. A call that has none (the turn
        ended between them) is given one saying so; a result with no call is dropped."""
        asked = {c["id"] for m in messages if m.get("role") == "assistant" for c in m.get("tool_calls") or []}
        i = 0
        while i < len(messages):
            m = messages[i]
            if m.get("role") == "tool" and m.get("tool_call_id") not in asked:
                del messages[i]
                continue
            if m.get("role") == "assistant" and m.get("tool_calls"):
                j = i + 1
                got = set()
                while j < len(messages) and messages[j].get("role") == "tool":
                    got.add(messages[j].get("tool_call_id"))
                    j += 1
                missing = [c for c in m["tool_calls"] if c["id"] not in got]
                for c in missing:
                    messages.insert(j, {"role": "tool", "tool_call_id": c["id"], "name": c["function"]["name"],
                                        "content": "not run: the turn ended first"})
                    j += 1
                i = j
                continue
            i += 1
