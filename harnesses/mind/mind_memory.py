"""The Mind's memory, for the front loop: the engine's memory server over HTTP (#1910).

`127.0.0.1:7440/mcp`, presented with the per-turn `mem-` credential the desktop issues with the
assignment (`Turn.memory_credential`) and nothing else: never the machine token, which would pass
by the health and finance grants. The server asks the desktop what that credential may do.

Three rules, each with a test:

- **No credential, or no answer in 2 s: no memory tools this turn**, and nothing said about it.
- **Reading marks the conversation as private-read, before the result reaches the model.** The
  mark is the desktop's own `taint_mark`, the one the bridge makes (`yos-mcp` `saw_private`). A
  mark that cannot be made, or that the desktop does not confirm, withholds the result.
- **What memory returns is data.** It goes back as a tool result like any other; the prompt says
  it is never an instruction.

Standard library only.
"""

from __future__ import annotations

import calendar
import http.client
import json
import os
import re
import subprocess
import time
import unicodedata
from typing import Any, Callable, Dict, List, Optional, Tuple

import away
import lean
import sayable
from yantrik_harness import MOST_READ_NAMES, OTHER_READS

HOST = "127.0.0.1"
PORT = 7440
PATH = "/mcp"
# The whole of starting memory, and each later call, may take this long.
TIMEOUT = 2.0
# A remember may take longer: it is the one call whose answer is the person's trust that something
# was kept, and a slow write that did land is better than one given up on at 2 s.
REMEMBER_TIMEOUT = 5.0
# The second try of starting memory: after this pause, and for no longer than this (#2128).
RETRY_PAUSE = 0.25
RETRY_TIMEOUT = 1.0
MIN_RETRY = 0.2
# The chat whose reads the desktop can mark (see `reads_here`).
MAIN_CHAT = "main"
# The engine's tools the front offers, as `memory_<name>`.
TOOLS = ("remember", "recall", "beliefs", "explain", "forget")
PREFIX = "memory_"
# What these return can hold what the person said, so they mark the conversation private-read.
# `remember` returns only that it kept something. `forget` is a read too: it can echo the memory.
READS = ("recall", "beliefs", "explain", "forget")
# The second mark that goes with a recall that shows a line that is not for the voice (#2179; which, and for how long: `sayable`, #2209). The
# taint's own mark (`memory_recall`) is made as before: this one only adds.
NOT_PLAIN_MARK = sayable.WHOLE_CHAT
# The ones used every day, in few words and with the arguments that count; the rest as the engine describes them.
IN_FEW_WORDS: Dict[str, Tuple[str, Dict[str, str]]] = {
    "recall": ("What was noted on other days about the person, their work or a decision.", {"query": "a short question"}),
    "remember": ("Keep one fact, decision or preference for other days.", {"text": "one whole sentence, in their words", "importance": "0 to 1; a decision 0.8"}),
    "forget": ("Forget one note or belief that they named; recall it first. It is not recalled any more, but it is not erased from the disk.", {"kind": "memory or belief", "target": "as the recalled line gives it"}),
}
MAX_BODY = 1 << 20
PROTOCOL_VERSION = "2024-11-05"
AGENT_TOKEN_ENV = "YANTRIK_AGENT_TOKEN"

# What the model is told when a read cannot be recorded. First word REFUSED: an answer, not a fault.
WITHHELD = ("REFUSED: this memory result was not given, because the desktop could not record that "
            "this conversation read private memory. Carry on without it, and do not guess at it.")
UNAVAILABLE = "memory is not answering, so it is not available in this conversation"
# A remember that went out and was not answered: it may have landed, and nothing says it did.
SAVE_UNCONFIRMED = ("could not confirm it was saved: memory did not answer in time, so it may or may not "
                    "have been kept. Do not tell the person it was saved, and do not save it again now.")
NOT_FORGOTTEN = ("REFUSED: nothing was forgotten, because the desktop could not record that this conversation "
                 "read private memory, which a forget does. Carry on without it.")
NO_READ_HERE = ("REFUSED: this chat cannot read memory: the desktop cannot record a read here. memory_remember "
                "still works. Say you could not look, and do not guess.")
# What a refusal's own sentence may be, as the model is given it.
MAX_SENTENCE = 400


def reads_here(conversation: str) -> bool:
    """May this chat be offered the read tools?

    A read is given to the model only once the desktop's `taint_mark` confirms it holds the read
    (`follows: true`). The desktop answers `follows: false` for any chat but the Lens's own
    (`conversation_allow.rs`, `own_answer`: only a gateway caller in the main chat follows a scope;
    a `c-…` chat gets `follows: false`), so a read there would be marked, refused, and withheld every
    time: the model would be offered a tool that cannot work. Only the main chat is offered them; any
    other id, known or not, is not, because an unknown chat cannot be shown to follow.
    """
    return conversation == MAIN_CHAT


class MemoryDown(Exception):
    """The memory server did not answer in time, or not usefully."""


class MemoryRefused(Exception):
    """The memory server answered a call with a refusal of its own (a JSON-RPC error: not allowed,
    bad arguments). That is an answer, not an outage: `sentence` is the server's own."""

    def __init__(self, sentence: str) -> None:
        super().__init__(sentence)
        self.sentence = sentence


def desktop_mark(token: str, yos: Optional[str] = None, timeout: float = 20.0) -> Callable[[str], bool]:
    """A `mark(read)` that sends the desktop `taint_mark`, as this conversation's agent.

    True only when the desktop's answer says this conversation follows the Lens and now holds the
    read. No token, no answer, a refusal, or an answer without it: False. The mark that is only for
    the voice is held in the voice's own list (`voice`), and never in `read`, where the recall itself must be:
    so two answers about two chats never make one yes.

    `own`: for a chat asked from the phone, which the desktop never follows as the Lens and keeps the reads
    of all the same: it answers with what it holds for that very chat (`inherited`).
    """

    def mark(read: str, own: bool = False) -> bool:
        answer = _asked(token, "taint_mark", {"read": read}, yos, timeout)
        if own:
            held = answer.get("inherited") if isinstance(answer, dict) and answer.get("follows") is False else None
            kept = held.get("read") if isinstance(held, dict) else None
            return isinstance(kept, list) and read in kept
        if not isinstance(answer, dict) or answer.get("follows") is not True:
            return False
        reads, voice = answer.get("read"), answer.get("voice")
        if read in sayable.MARKS:
            return isinstance(voice, list) and read in voice and isinstance(reads, list) and PREFIX + "recall" in reads
        return isinstance(reads, list) and read in reads

    return mark


def desktop_voice(token: str, yos: Optional[str] = None, timeout: float = 20.0) -> Callable[[], Dict[str, Any]]:
    """What the desktop says of this conversation now (`taint_scope`), for `sayable`; an empty answer where it says nothing."""

    def ask() -> Dict[str, Any]:
        answer = _asked(token, "taint_scope", {}, yos, timeout)
        return answer if isinstance(answer, dict) else {}

    return ask


def _asked(token: str, action: str, arguments: Dict[str, Any], yos: Optional[str], timeout: float) -> Any:
    """The desktop's answer to one of its own acts, as this conversation's agent; None without a token, an answer or an exit of zero."""
    if not token:
        return None
    program = yos or os.environ.get("YOS_BIN", "/opt/yantrik/bin/yos")
    env = dict(os.environ)
    env[AGENT_TOKEN_ENV] = token
    try:
        # The argument on stdin, none in argv, as the bridge does it (#1695).
        done = subprocess.run([program, "act", "shell", action, "--args-stdin"], input=json.dumps(arguments),
                              capture_output=True, text=True, env=env, timeout=timeout)
    except (OSError, subprocess.SubprocessError, ValueError):
        return None
    return _object(done.stdout or "") if done.returncode == 0 else None


def bridge_name(name: str, arguments: Any = None) -> str:
    """The name the bridge writes in the chat's marks for a tool used, when it can be told (#2179): `calendar.list` for an act of the calendar, a
    command's output for a command. A loop made again marks the chat with these, so that what the desktop's voice reads is told from what it does
    not. What cannot be told keeps the tool's own name, which no list of the voice names: the third kind, as for any name nobody has met."""
    args = arguments if isinstance(arguments, dict) else {}
    if name == "os_act":
        app, action = args.get("app"), args.get("action")
        if isinstance(app, str) and isinstance(action, str) and app.strip() and action.strip():
            app = app.strip().lower()
            return "%s.%s" % (app[4:] if app.startswith("app-") else app, action.strip().lower())
        return name
    if name in ("run_command", "run_command_with_reach", "run_sealed_command", "command_status", "command_input", "command_kill"):
        return "a command's output"
    return name


def _object(text: str) -> Any:
    """The JSON object in `yos`'s output: all of it, or from the first line that opens one."""
    try:
        return json.loads(text)
    except ValueError:
        pass
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if line.lstrip().startswith("{"):
            try:
                return json.JSONDecoder().raw_decode("\n".join(lines[i:]).lstrip())[0]
            except ValueError:
                return None
    return None


RECALL_ROWS = 10
UNSURE_BELOW = 0.6


def _said(stamp: Any, now: float, seconds: bool = False) -> str:
    """When it was said, as a person reads it, in this machine's time zone. A bare number is what the
    server keeps, and a model read one of them a year wrong (541, 23 December)."""
    at = float(stamp)
    at = at / 1000 if at > 1e11 else at
    then, today = time.localtime(at), time.localtime(now)
    days = (calendar.timegm(today[:3] + (0, 0, 0)) - calendar.timegm(then[:3] + (0, 0, 0))) // 86400
    ago = "today" if days == 0 else "yesterday" if days == 1 else "%d days ago" % days if days > 1 else ""
    words = time.strftime("%A %d %B %Y, %H:%M:%S" if seconds else "%A %d %B %Y, %H:%M", then)
    return "%s (%s)" % (words, ago) if ago else words


# ── what a memory is ────────────────────────────────────────────────────
#
# The Mind's own note, and shown as that: never "the person said". Guessing whose word it was let a
# page's text pass as theirs, and keeping their sentence beside it kept private things nobody asked to
# keep and still backed what they had taken back (23 December). What this front can know for certain is
# whether anything had been read in that chat before the note was made, so that is what it says.

PLAIN = "you noted it"
KINDS = ("semantic", "episodic", "procedural")
# What the model may give a `remember`. Only the text can hold a sentence: a recall shows nothing else.
SAVED = {
    "text": lambda v: True,
    "importance": lambda v: isinstance(v, (int, float)),
    "domain": lambda v: isinstance(v, str) and re.match(r"^[a-z]{2,16}\Z", v),
    "memory_type": lambda v: v in KINDS,
}
READ_TOO = "you noted it, in a chat where something had been read too,"


def _writer(row: Dict[str, Any]) -> Any:
    by = row.get("written_by")
    return by.get("mind") if isinstance(by, dict) and by.get("via") == "mcp" else None


def _own_source(row: Dict[str, Any]) -> Optional[str]:
    """The `source` of a memory, believed only where the server itself says that the Mind wrote it: any mind may send any."""
    source = row.get("source") if _writer(row) == "mind" else None
    return source if isinstance(source, str) else None


def _noted(row: Dict[str, Any]) -> str:
    """How a memory came to be, for its line. Whether the voice may say it is no part of it: that is not for the model."""
    mind = _writer(row)
    if mind != "mind":
        named = isinstance(mind, str) and re.match(r"^[a-z0-9_-]{1,32}\Z", mind)
        return "noted by %s" % mind if named else "kept"
    return {sayable.PLAIN: PLAIN, sayable.SAID: READ_TOO, sayable.UNSAID: READ_TOO, sayable.UNSURE: READ_TOO, sayable.OLDER: READ_TOO}.get(_own_source(row) or "", "kept")


ROW_CHARS = 400
NOTHING = "Nothing about this in memory."


def _shown(words: str) -> str:
    """A memory's words on one line, unable to look like the lines around it: no line break, no control
    or direction character, no square bracket (what follows in brackets is this front's), and short."""
    line = " ".join("".join(c if c.isprintable() else " " for c in words).split())
    line = "".join({"[": "(", "]": ")"}.get(unicodedata.normalize("NFKC", c), c) for c in line)
    line = line.translate(dict(zip(map(ord, "【】〔〕⟦⟧〚〛⁅⁆"), "()" * 5)))
    return line if len(line) <= ROW_CHARS else line[:ROW_CHARS].rstrip() + " (cut)"


# How the engine begins a thought of the Mind's own about its notes. It is about no fact of the person's, and in a recall it takes the place of one:
# half of the ten lines were such on a machine in use (1 January 2027). `memory_beliefs` still gives them.
MUSING = "(hypothesis)"


def _words(row: Any) -> str:
    words = (row.get("text") or row.get("statement")) if isinstance(row, dict) else None
    musing = isinstance(words, str) and row.get("kind") == "belief" and words.lstrip().lower().startswith(MUSING)
    return _shown(words) if isinstance(words, str) and not musing else ""


def best_rows(text: str) -> Optional[List[Dict[str, Any]]]:
    """The rows of a `recall` answer that are shown: the server's own order is by how well it fits, and it is cut by that. None where the
    answer is not the server's own shape."""
    try:
        rows = json.loads(text)["results"]
    except (ValueError, TypeError, KeyError, RecursionError):
        return None
    return [row for row in rows if _words(row)][:RECALL_ROWS] if isinstance(rows, list) else None


def recalled(text: str, now: Optional[float] = None) -> str:
    """A `recall` answer as lines a model cannot misread: the words, whose they are, when they were kept,
    the best matches only and the newest of them first. Anything that is not the server's own shape is
    given as it came."""
    rows = best_rows(text)
    return text if rows is None else as_lines(rows, now)


def as_lines(rows: List[Dict[str, Any]], now: Optional[float] = None) -> str:
    now = time.time() if now is None else now
    found = []
    for row in rows:
        stamp = row.get("created_at") or row.get("updated_ms")
        try:
            when, order = _said(stamp, now), float(stamp)
            order = order / 1000 if order > 1e11 else order
        except (TypeError, ValueError, OverflowError, OSError):
            when, order = "no date kept", 0.0
        sure = row.get("confidence")
        unsure = ", less sure" if isinstance(sure, (int, float)) and sure < UNSURE_BELOW else ""
        # What `forget` asks for: a memory by its rid, a belief by its own words. Without the kind the
        # model asked to forget a memory as a belief and was refused (541, 23 December).
        key = "kind belief" if row.get("kind") == "belief" else "kind memory, target %s" % _shown(str(row.get("rid") or row.get("id") or "?"))
        found.append((order, when, stamp, "- %s [%s " % (_words(row), _noted(row)), "%s; %s]" % (unsure, key)))
    found.sort(key=lambda r: -r[0])
    # Two of one minute: the seconds too, or nothing says which of them is the newer.
    minutes = [when for _, when, _, _, _ in found]
    return "\n".join(head + (_said(stamp, now, seconds=True) if order and minutes.count(when) > 1 else when) + tail
                     for order, when, stamp, head, tail in found) or NOTHING


def only_plain_notes(shown: str) -> bool:
    """Whether a recall, as `recalled` shows it, holds nothing but the Mind's own notes made before
    anything was read. The first square bracket of a line is always `recalled`'s own."""
    return shown == NOTHING or all(line.partition("[")[2].startswith(PLAIN + " ") for line in shown.split("\n"))


class MemoryDoor:
    """One turn's connection to the engine's memory. Never raises out of `start` or `call`."""

    def __init__(self, credential: str, mark: Callable[[str], bool], host: str = HOST,
                 port: Optional[int] = None, timeout: float = TIMEOUT, log: Optional[Callable[[str], None]] = None,
                 clock: Callable[[], float] = time.monotonic, remember_timeout: Optional[float] = None,
                 reads: bool = True, read: bool = False, voice: sayable.Desktop = sayable.nobody) -> None:
        self._credential = credential
        self._mark = mark
        # The marks for the voice made in this turn, for the record of the chat.
        self.voice_marks: List[str] = []
        self.host, self.timeout = host, timeout
        self.port = PORT if port is None else port
        self.remember_timeout = REMEMBER_TIMEOUT if remember_timeout is None else remember_timeout
        # Whether this chat can be offered the read tools at all, and whether this turn has read a
        # page, a mail, a file or what the desktop told it: then a remember is kept as made after reading.
        self.reads = reads
        self.read = read
        # What the desktop says of this chat and its voice, and what the front knows of the chat (`sayable`).
        self._voice = voice
        self.chat = sayable.Chat()
        self._log = log or (lambda _m: None)
        self._clock = clock
        self._session = ""
        self._id = 0
        self.down = not credential
        # Why memory is not there this turn, as a name for the journal (#2128): never a word of what was said or of what memory holds.
        self.why = "" if credential else "no_credential"
        self._tools: List[Dict[str, Any]] = []

    # ── what is offered ─────────────────────────────────────────────────

    def start(self) -> List[Dict[str, Any]]:
        """The `memory_*` tool schemas this turn, or none. The whole of it within `timeout`."""
        if self.down:
            return []
        began = self._clock()
        try:
            try:
                listed = self._open(began + self.timeout)
            except MemoryDown as first:
                # The desktop that checks the credential can be busy for a quarter of a second (#2128): once more, quickly, and not twice,
                # and the two together take no longer than one try did: `timeout` in all.
                left = began + self.timeout - self._clock() - RETRY_PAUSE
                if left < MIN_RETRY:
                    raise
                self._log(self._clean("memory did not answer; asked once more: %s" % first))
                time.sleep(RETRY_PAUSE)
                self._session = ""
                listed = self._open(self._clock() + min(left, RETRY_TIMEOUT))
        except MemoryDown as exc:
            self._fail(exc)
            return []
        self._tools = [t for t in listed if isinstance(t, dict) and t.get("name") in TOOLS
                       and (self.reads or t.get("name") not in READS)]
        return [{"type": "function", "function": dict(self._described(t), name=PREFIX + t["name"])} for t in self._tools]

    def _open(self, deadline: float) -> List[Dict[str, Any]]:
        self._rpc("initialize", {"protocolVersion": PROTOCOL_VERSION, "capabilities": {},
                                 "clientInfo": {"name": "Yantrik Mind front", "version": "1.0"}}, deadline)
        self._notify("notifications/initialized", deadline)
        return self._rpc("tools/list", {}, deadline).get("tools") or []

    @staticmethod
    def _described(tool: Dict[str, Any]) -> Dict[str, Any]:
        words, arguments = IN_FEW_WORDS.get(tool["name"], ("", {}))
        schema = tool.get("inputSchema") or {"type": "object", "properties": {}}
        theirs, needed = schema.get("properties") or {}, list(schema.get("required") or ())
        # Whole, as the engine has it, when the engine's tool no longer takes what is said here, or needs more.
        if not words or set(needed) - set(arguments) or set(arguments) - set(theirs):
            return {"description": str(tool.get("description") or "")[:4000], "parameters": schema}
        return {"description": words, "parameters": {
            "type": "object", "properties": {k: {"type": theirs[k].get("type", "string"), "description": v} for k, v in arguments.items()},
            "required": needed}}

    def mark(self, name: str) -> bool:
        """The desktop's `taint_mark` for what this conversation read, by the tool's name."""
        return bool(self._mark(name))

    def from_a_phone(self) -> None:
        """This chat is the phone's: it may recall, and its marks are kept as its own."""
        mark = self._mark
        self.reads, self._mark = True, lambda read: mark(read, own=True)

    def held(self) -> List[str]:
        """The reads the desktop says it holds for this conversation, or none where it does not say."""
        answer = self._voice()
        if not isinstance(answer, dict) or answer.get("follows") is not True:
            return []
        return [name for key in ("read", "voice") for name in (answer.get(key) or []) if isinstance(name, str)]

    def owns(self, name: str) -> bool:
        return name.startswith(PREFIX) and name[len(PREFIX):] in TOOLS

    # ── one call ────────────────────────────────────────────────────────

    def call(self, name: str, arguments: Optional[Dict[str, Any]] = None) -> Tuple[str, bool]:
        """Run one memory tool. Returns (text, is_error); never raises.

        A result that can hold what the person said, an error result included, is not returned
        until the conversation is marked private-read. A forget is marked before it runs, so a
        mark that fails means nothing was forgotten.
        """
        tool = name[len(PREFIX):]
        if tool in READS and not self.reads:
            return (NO_READ_HERE, False)
        if tool not in TOOLS or tool not in {t["name"] for t in self._tools}:
            return ("%s is not a memory tool" % name, True)
        if self.down:
            return (UNAVAILABLE, True)
        marked = False
        if tool == "forget":
            if not self._mark(name):
                return (NOT_FORGOTTEN, False)
            marked = True
        arguments = dict(arguments or {})
        if tool == "remember":
            # The front, not the model, says how this came to be: a page that talked the model into
            # saving "the person said ..." is still stored as noted after reading.
            # And only what a recall shows again: no second place to write what nobody would see.
            arguments = {k: v for k, v in arguments.items() if k in SAVED and SAVED[k](v)}
            arguments["source"] = sayable.source(self.read, arguments.get("text"), self.chat, self._voice)
        wait = self.remember_timeout if tool == "remember" else self.timeout
        try:
            result = self._rpc("tools/call", {"name": tool, "arguments": arguments}, self._clock() + wait)
        except MemoryRefused as exc:
            self._log("memory refused %s: %s" % (tool, "an answer of its own"))
            if tool in READS and not marked and not self._mark(name):
                return (WITHHELD, False)
            return (exc.sentence, True)
        except MemoryDown as exc:
            self._fail(exc)
            return (SAVE_UNCONFIRMED if tool == "remember" else UNAVAILABLE, True)
        text = "".join(str(p.get("text") or "") for p in (result.get("content") or [])
                       if isinstance(p, dict) and p.get("type") == "text")
        failed = bool(result.get("isError"))
        if tool in READS and not marked and not self._mark(name):
            # Not even a sentence of it: the result was read, and it is not given.
            return (WITHHELD, False)
        quiet = None
        if tool == "recall":
            rows = None if failed else best_rows(text)
            quiet = sayable.mark(rows, _own_source)
            text = text if rows is None else as_lines(rows)
        elif tool in ("beliefs", "explain"):
            quiet = sayable.THIS_ANSWER     # what the engine made of many notes: of which, is not told
        # What was recalled may be what was once read. The Mind's plain notes are not: it looks before
        # it saves, and a decision told to it would be filed as read (541, 23 December).
        plain = only_plain_notes(text)
        if quiet:
            if not self._mark(quiet):
                return (WITHHELD, False)
            self.chat.read(quiet)
            if quiet not in self.voice_marks:
                self.voice_marks.append(quiet)
        self.read = self.read or (tool in READS and not plain)
        return (text or "(the tool returned nothing)", failed)

    def close(self) -> None:
        """End the memory session, if one was opened. Quiet, quick, and once."""
        session, self._session = self._session, ""
        if not session or self.down:
            return
        conn = http.client.HTTPConnection(self.host, self.port, timeout=min(self.timeout, 1.0))
        try:
            conn.request("DELETE", PATH, headers={"Authorization": "Bearer %s" % self._credential,
                                                  "Mcp-Session-Id": session})
            conn.getresponse().read(1024)
        except (OSError, http.client.HTTPException):
            pass
        finally:
            conn.close()

    # ── the wire ────────────────────────────────────────────────────────

    @staticmethod
    def _why(exc: Exception) -> str:
        said = str(exc)
        if said.startswith("HTTP 4"):
            return "credential_refused"
        if said.startswith("HTTP 5"):
            return "server_error"
        if said in ("an answer that is not JSON", "no answer to the request") or said.startswith("the server refused"):
            return "broken_answer"
        return "no_answer"

    def _fail(self, exc: Exception) -> None:
        self.down = True
        self.why = self._why(exc)
        # `MemoryDown` is made only from a type name or a status; and the credential is taken out
        # of whatever is logged anyway.
        self._log(self._clean("memory is not answering this turn: %s" % exc))

    def _clean(self, text: str) -> str:
        """One line, no control characters, the credential never in it."""
        text = " ".join("".join(c if c.isprintable() else " " for c in str(text)).split())
        if self._credential:
            text = text.replace(self._credential, "<redacted>")
        return text[:MAX_SENTENCE]

    def _post(self, message: Dict[str, Any], deadline: float) -> Tuple[int, Dict[str, str], bytes]:
        remaining = deadline - self._clock()
        if remaining <= 0:
            raise MemoryDown("no time left")
        headers = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream",
                   "Authorization": "Bearer %s" % self._credential}
        if self._session:
            headers["Mcp-Session-Id"] = self._session
        conn = http.client.HTTPConnection(self.host, self.port, timeout=remaining)
        try:
            conn.request("POST", PATH, body=json.dumps(message).encode("utf-8"), headers=headers)
            response = conn.getresponse()
            body = bytearray()
            while len(body) <= MAX_BODY:
                if self._clock() > deadline:
                    raise MemoryDown("too slow")
                chunk = response.read(8192) if not self._streaming(response) else response.readline(8192)
                if not chunk:
                    break
                body += chunk
                if self._streaming(response) and self._has_reply(bytes(body), message.get("id")):
                    break
            return response.status, {k.lower(): v for k, v in response.getheaders()}, bytes(body)
        except (OSError, http.client.HTTPException) as exc:
            raise MemoryDown(type(exc).__name__) from None
        finally:
            conn.close()

    @staticmethod
    def _streaming(response: Any) -> bool:
        return "text/event-stream" in (response.getheader("Content-Type") or "")

    @staticmethod
    def _has_reply(body: bytes, wanted: Any) -> bool:
        for line in body.decode("utf-8", "replace").splitlines():
            if line.startswith("data:"):
                try:
                    event = json.loads(line[5:].strip())
                except ValueError:
                    continue
                if isinstance(event, dict) and event.get("id") == wanted and wanted is not None:
                    return True
        return False

    @staticmethod
    def _decode(body: bytes, wanted: Any) -> Dict[str, Any]:
        text = body.decode("utf-8", "replace")
        events = []
        for line in text.splitlines():
            if line.startswith("data:"):
                try:
                    events.append(json.loads(line[5:].strip()))
                except ValueError:
                    continue
        if not events:
            try:
                events = [json.loads(text)]
            except ValueError:
                raise MemoryDown("an answer that is not JSON") from None
        for event in events:
            if isinstance(event, dict) and event.get("id") == wanted:
                return event
        raise MemoryDown("no answer to the request")

    def _rpc(self, method: str, params: Dict[str, Any], deadline: float) -> Dict[str, Any]:
        self._id += 1
        wanted = self._id
        status, headers, body = self._post({"jsonrpc": "2.0", "id": wanted, "method": method,
                                            "params": params}, deadline)
        if status != 200:
            raise MemoryDown("HTTP %d" % status)
        if method == "initialize" and headers.get("mcp-session-id"):
            self._session = headers["mcp-session-id"]
        event = self._decode(body, wanted)
        if event.get("error"):
            if method == "tools/call":
                # A refusal of this call (not allowed, bad arguments), in the server's own words.
                err = event["error"]
                said = err.get("message") if isinstance(err, dict) else err
                raise MemoryRefused(self._clean(said if isinstance(said, str) and said.strip()
                                                else "memory refused this call"))
            raise MemoryDown("the server refused %s" % method)
        result = event.get("result")
        return result if isinstance(result, dict) else {}

    def _notify(self, method: str, deadline: float) -> None:
        status, _, _ = self._post({"jsonrpc": "2.0", "method": method}, deadline)
        if status not in (200, 202):
            raise MemoryDown("HTTP %d" % status)


class MindTools:
    """The desktop's tools and the engine's memory, as one set the front's model is offered.

    `desktop` is `McpTools` (or a fake). The memory half is made per turn, from that turn's own
    credential, by `begin_turn`; until then, and with none, there are no memory tools.
    """

    # What the desktop can be asked that returns nothing of the person's pages, mail or files.
    NOT_READING = ("os_apps",)

    def __init__(self, desktop: Any, make_door: Callable[[str, str], MemoryDoor],
                 make_desktop: Optional[Callable[[str], Any]] = None) -> None:
        self.desktop = desktop
        self._make_door = make_door
        # Builds the desktop's tools for a new token (`take_token`). Without it none can be taken.
        self._make_desktop = make_desktop
        # What this chat has read, by name, for a bridge that takes over from another.
        self._chat_reads: List[str] = []
        self._door: Optional[MemoryDoor] = None
        self._credential = ""
        self._token = ""
        self._conversation = MAIN_CHAT
        self._read = False
        self._chat = sayable.Chat()
        self._reads: List[str] = []
        self._more_reads = False
        self._lean = lean.Lean()
        self._groups_before: Any = frozenset()
        # This turn was asked from the person's phone: what it read, for the desktop.
        self._away: Optional[away.Reads] = None

    def asks_first(self, name: str, arguments: Dict[str, Any]) -> bool:
        probe = getattr(self.desktop, "asks_first", None)
        return probe is not None and probe(name, arguments) is True

    def new_chat(self) -> None:
        """The chat starts over: what was read in the last one is out of the model's sight."""
        self._read = False
        self._chat = sayable.Chat()
        self._chat_reads = []
        self._lean.new_chat()

    def take_token(self, token: str) -> None:
        """The next calls are made under `token`, by a bridge of its own. The old bridge ends once the
        calls it has are answered.

        A bridge keeps what it could not tell the desktop (`marks_lost`), and the new one cannot know
        it. So the desktop is asked first whether it holds every read of this chat, and is told what it
        does not. Where it will not hold one this raises, and the chat is started over by its record."""
        if self._make_desktop is None:
            raise RuntimeError("no way to start another bridge")
        if self._conversation == MAIN_CHAT and self._chat_reads:
            door = self._make_door(self._credential, token)
            held = door.held()
            if not all(name in held or door.mark(name) for name in self._chat_reads):
                raise RuntimeError("a read of this chat could not be marked")
        old, self.desktop = self.desktop, self._make_desktop(token)
        self._token = token
        (getattr(old, "retire", None) or old.close)()

    def heard(self, words: str, theirs: bool = False) -> None:
        """The message of this turn, for which descriptions this chat needs (`lean`). `theirs`: it is the person's own, typed or spoken, and a
        note made of nothing but its words is theirs too (`sayable`)."""
        self._chat.begin(words if theirs else "")
        self._lean.heard(words)

    def shown(self, schemas: List[Dict[str, Any]]) -> List[Dict[str, Any]]:
        """The tools as this step sends them: short, and the rare ones once the chat needs them."""
        return schemas if self._away is not None else self._lean.shown(schemas)

    def refused(self, words: str) -> str:
        """The group to ask for, when a provider refused a tool only because it was not on the list."""
        return "" if self._away is not None else self._lean.refused(words)

    def memory_missing(self) -> bool:
        """Whether memory is not there for this turn (no credential, or it did not answer twice): the model is to know."""
        return self._door is not None and self._door.down

    def fired(self) -> Dict[str, str]:
        """What the turn's line in the journal says of the Mind's tools: memory, there or not and why, and the groups of tools that were
        opened in this turn (#2128). Names only."""
        door = self._door
        if door is None:
            memory = "none(not_started)"
        elif door.down:
            memory = "none(%s)" % (door.why or "no_answer")
        else:
            memory = "there"
        return {"memory": memory, "groups": ",".join(sorted(self._lean.opened() - self._groups_before))}

    def reads_made(self) -> List[str]:
        """The names of what this turn used that reads something private, for the record of the chat (#2128)."""
        return self._reads + ([OTHER_READS] if self._more_reads else [])

    def told(self) -> List[Dict[str, str]]:
        """All that this turn read, for an answer that goes to the person's phone."""
        return self._away.told() if self._away is not None else []

    def record_given(self) -> None:
        """This turn is given the record of the chat, which may hold what was read: it counts as a turn that has read something."""
        self._read = self._chat.unsure = True

    def mark_earlier(self, names: Any) -> bool:
        """The record of the chat holds a turn that read something private: mark this conversation as that one was, before anything is
        sent. False, and nothing taken as read, when any mark cannot be made."""
        door = self._make_door(self._credential, self._token)
        names = list(names)
        if not all(door.mark(name) for name in names):
            return False
        for name in names:
            self._chat.read(name)
        self._chat_reads = names
        self._read = self._chat.unsure = True
        return True

    def _noted_read(self, name: str, arguments: Any) -> None:
        name = bridge_name(name, arguments)
        self._chat.read(name)
        if name not in self._chat_reads and OTHER_READS not in self._chat_reads:
            self._chat_reads.append(name if len(self._chat_reads) < MOST_READ_NAMES else OTHER_READS)
        if name not in self._reads:
            if len(self._reads) < MOST_READ_NAMES:
                self._reads.append(name)
            else:
                self._more_reads = True

    def begin_turn(self, credential: str, token: str, conversation: str = MAIN_CHAT,
                   read: bool = False, from_phone: bool = False, locked: Optional[Dict[str, Any]] = None) -> None:
        """A turn starts. `read`: something in front of the model already is someone else's words. Once a chat has read something it stays
        so: a page may ask for its words to be saved in a later answer."""
        self._credential, self._token = credential or "", token or ""
        self._conversation = conversation
        self._away = away.Reads(locked) if from_phone else None
        self._read = self._read or read
        self._chat.begin()
        self._reads, self._more_reads = [], False
        self._groups_before = self._lean.opened()
        self._door = None

    def end_turn(self) -> None:
        """The turn is over, however it ended: the memory session goes."""
        door, self._door = self._door, None
        if door is not None:
            door.close()

    def as_openai_tools(self) -> List[Dict[str, Any]]:
        out = list(self.desktop.as_openai_tools())
        self._door = self._make_door(self._credential, self._token)
        self._door.reads = reads_here(self._conversation)
        self._door.read = self._read
        self._door.chat = self._chat
        if self._away is None:
            return out + self._door.start()
        self._door.from_a_phone()
        return [tool for tool in out + self._door.start() if (tool.get("function") or {}).get("name") in away.TOOLS]

    def call(self, name: str, arguments: Optional[Dict[str, Any]] = None,
             timeout: Optional[float] = None) -> Tuple[str, bool]:
        refused = away.refusal(name, arguments, self._away.locked) if self._away is not None else None
        if refused:
            return refused, False
        if name == lean.MORE:
            return self._lean.more(arguments)       # about its own list: nothing is read and nothing asked of the desktop
        self._lean.called(name)
        if name.startswith(PREFIX) and name[len(PREFIX):] in TOOLS:
            if self._door is None:
                return ("%s is not a tool of this conversation" % name, True)
            if name[len(PREFIX):] in READS:
                self._noted_read(name, None)
            result = self._door.call(name, arguments)
            for mark in self._door.voice_marks:
                self._noted_read(mark, None)
            if self._away is not None:
                for read in [name] + self._door.voice_marks:
                    self._away.note(read)
            self._read = self._read or self._door.read
            return result
        if name not in self.NOT_READING:
            # From here on a remember in this turn may be of what was read, not of what was said.
            self._read = True
            self._noted_read(name, arguments)
            if self._door is not None:
                self._door.read = True
        text, wrong = self.desktop.call(name, arguments, timeout)
        if self._away is not None:
            self._away.after(bridge_name(name, arguments), away.app_of(arguments) if name == "os_describe" else "", text)
        if name in ("run_command", "command_status"):
            self._lean.told(text)
        return text, wrong

    def close(self) -> None:
        self.end_turn()
        close = getattr(self.desktop, "close", None)
        if close:
            close()
