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
import subprocess
import time
from typing import Any, Callable, Dict, List, Optional, Tuple

HOST = "127.0.0.1"
PORT = 7440
PATH = "/mcp"
# The whole of starting memory, and each later call, may take this long.
TIMEOUT = 2.0
# The engine's tools the front offers, as `memory_<name>`.
TOOLS = ("remember", "recall", "beliefs", "explain", "forget")
PREFIX = "memory_"
# What these return can hold what the person said, so they mark the conversation private-read.
# `remember` returns only that it kept something. `forget` is a read too: it can echo the memory.
READS = ("recall", "beliefs", "explain", "forget")
MAX_BODY = 1 << 20
PROTOCOL_VERSION = "2024-11-05"
AGENT_TOKEN_ENV = "YANTRIK_AGENT_TOKEN"

# What the model is told when a read cannot be recorded. First word REFUSED: an answer, not a fault.
WITHHELD = ("REFUSED: this memory result was not given, because the desktop could not record that "
            "this conversation read private memory. Carry on without it, and do not guess at it.")
UNAVAILABLE = "memory is not answering, so it is not available in this conversation"


class MemoryDown(Exception):
    """The memory server did not answer in time, or not usefully."""


def desktop_mark(token: str, yos: Optional[str] = None, timeout: float = 20.0) -> Callable[[str], bool]:
    """A `mark(read)` that sends the desktop `taint_mark`, as this conversation's agent.

    True only when the desktop's answer says this conversation follows the Lens and now holds the
    read. No token, no answer, a refusal, or an answer without it: False.
    """

    def mark(read: str) -> bool:
        if not token:
            return False
        program = yos or os.environ.get("YOS_BIN", "/opt/yantrik/bin/yos")
        env = dict(os.environ)
        env[AGENT_TOKEN_ENV] = token
        try:
            # The argument on stdin, none in argv, as the bridge does it (#1695).
            done = subprocess.run([program, "act", "shell", "taint_mark", "--args-stdin"],
                                  input=json.dumps({"read": read}), capture_output=True, text=True,
                                  env=env, timeout=timeout)
        except (OSError, subprocess.SubprocessError, ValueError):
            return False
        if done.returncode != 0:
            return False
        answer = _object(done.stdout or "")
        return (isinstance(answer, dict) and answer.get("follows") is True
                and isinstance(answer.get("read"), list) and read in answer["read"])

    return mark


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


def _said(stamp: Any, now: float) -> str:
    """When it was said, as a person reads it, in this machine's time zone. A bare number is what the
    server keeps, and a model read one of them a year wrong (541, 23 December)."""
    at = float(stamp)
    at = at / 1000 if at > 1e11 else at
    then, today = time.localtime(at), time.localtime(now)
    days = (calendar.timegm(today[:3] + (0, 0, 0)) - calendar.timegm(then[:3] + (0, 0, 0))) // 86400
    ago = "today" if days == 0 else "yesterday" if days == 1 else "%d days ago" % days if days > 1 else ""
    words = time.strftime("%A %d %B %Y, %H:%M", then)
    return "%s (%s)" % (words, ago) if ago else words


def recalled(text: str, now: Optional[float] = None) -> str:
    """A `recall` answer as lines a model cannot misread: the words, when they were said, newest first.
    Anything that is not the server's own shape is given as it came."""
    try:
        rows = json.loads(text)["results"]
    except (ValueError, TypeError, KeyError):
        return text
    if not isinstance(rows, list):
        return text
    now = time.time() if now is None else now
    found = []
    for row in rows:
        words = (row.get("text") or row.get("statement")) if isinstance(row, dict) else None
        if not isinstance(words, str) or not words.strip():
            continue
        stamp = row.get("created_at") or row.get("updated_ms")
        try:
            when, order = "said " + _said(stamp, now), float(stamp)
            order = order / 1000 if order > 1e11 else order
        except (TypeError, ValueError, OverflowError, OSError):
            when, order = "no date kept", 0.0
        sure = row.get("confidence")
        unsure = ", less sure" if isinstance(sure, (int, float)) and sure < UNSURE_BELOW else ""
        found.append((order, "- %s [%s%s; id %s]" % (" ".join(words.split()), when, unsure, row.get("rid") or row.get("id") or "?")))
    found.sort(key=lambda r: -r[0])
    return "\n".join(line for _, line in found[:RECALL_ROWS]) or "Nothing about this in memory."


class MemoryDoor:
    """One turn's connection to the engine's memory. Never raises out of `start` or `call`."""

    def __init__(self, credential: str, mark: Callable[[str], bool], host: str = HOST,
                 port: int = PORT, timeout: float = TIMEOUT, log: Optional[Callable[[str], None]] = None,
                 clock: Callable[[], float] = time.monotonic) -> None:
        self._credential = credential
        self._mark = mark
        self.host, self.port, self.timeout = host, port, timeout
        self._log = log or (lambda _m: None)
        self._clock = clock
        self._session = ""
        self._id = 0
        self.down = not credential
        self._tools: List[Dict[str, Any]] = []

    # ── what is offered ─────────────────────────────────────────────────

    def start(self) -> List[Dict[str, Any]]:
        """The `memory_*` tool schemas this turn, or none. The whole of it within `timeout`."""
        if self.down:
            return []
        deadline = self._clock() + self.timeout
        try:
            self._rpc("initialize", {"protocolVersion": PROTOCOL_VERSION, "capabilities": {},
                                     "clientInfo": {"name": "Yantrik Mind front", "version": "1.0"}}, deadline)
            self._notify("notifications/initialized", deadline)
            listed = self._rpc("tools/list", {}, deadline).get("tools") or []
        except MemoryDown as exc:
            self._fail(exc)
            return []
        self._tools = [t for t in listed if isinstance(t, dict) and t.get("name") in TOOLS]
        return [{
            "type": "function",
            "function": {
                "name": PREFIX + t["name"],
                "description": str(t.get("description") or "")[:4000],
                "parameters": t.get("inputSchema") or {"type": "object", "properties": {}},
            },
        } for t in self._tools]

    def owns(self, name: str) -> bool:
        return name.startswith(PREFIX) and name[len(PREFIX):] in TOOLS

    # ── one call ────────────────────────────────────────────────────────

    def call(self, name: str, arguments: Optional[Dict[str, Any]] = None) -> Tuple[str, bool]:
        """Run one memory tool. Returns (text, is_error); never raises.

        A result that can hold what the person said is not returned until the conversation is
        marked private-read.
        """
        tool = name[len(PREFIX):]
        if tool not in TOOLS or tool not in {t["name"] for t in self._tools}:
            return ("%s is not a memory tool" % name, True)
        if self.down:
            return (UNAVAILABLE, True)
        try:
            result = self._rpc("tools/call", {"name": tool, "arguments": arguments or {}},
                               self._clock() + self.timeout)
        except MemoryDown as exc:
            self._fail(exc)
            return (UNAVAILABLE, True)
        text = "".join(str(p.get("text") or "") for p in (result.get("content") or [])
                       if isinstance(p, dict) and p.get("type") == "text")
        failed = bool(result.get("isError"))
        if tool in READS and not failed and not self._mark(name):
            # Not even a sentence of it: the result was read, and it is not given.
            return (WITHHELD, False)
        if tool == "recall" and not failed:
            text = recalled(text)
        return (text or "(the tool returned nothing)", failed)

    # ── the wire ────────────────────────────────────────────────────────

    def _fail(self, exc: Exception) -> None:
        self.down = True
        # The credential is never in the message: `MemoryDown` is made only from the line below.
        self._log("memory is not answering this turn: %s" % exc)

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

    def __init__(self, desktop: Any, make_door: Callable[[str, str], MemoryDoor]) -> None:
        self.desktop = desktop
        self._make_door = make_door
        self._door: Optional[MemoryDoor] = None
        self._credential = ""
        self._token = ""

    def begin_turn(self, credential: str, token: str) -> None:
        self._credential, self._token = credential or "", token or ""
        self._door = None

    def as_openai_tools(self) -> List[Dict[str, Any]]:
        out = list(self.desktop.as_openai_tools())
        self._door = self._make_door(self._credential, self._token)
        return out + self._door.start()

    def list(self, refresh: bool = False) -> List[Dict[str, Any]]:
        return self.desktop.list(refresh)

    def call(self, name: str, arguments: Optional[Dict[str, Any]] = None,
             timeout: Optional[float] = None) -> Tuple[str, bool]:
        if name.startswith(PREFIX) and name[len(PREFIX):] in TOOLS:
            if self._door is None:
                return ("%s is not a tool of this conversation" % name, True)
            return self._door.call(name, arguments)
        return self.desktop.call(name, arguments, timeout)

    def close(self) -> None:
        self._door = None
        close = getattr(self.desktop, "close", None)
        if close:
            close()
