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

import json
import socket as _socket
import sys
import urllib.error
import urllib.request
from typing import Any, Dict, List, Optional, Tuple
from urllib.parse import urlsplit

from yantrik_harness import Handler, Turn, summary_line, tool_target

# Roughly 60k characters of history, ~15k tokens, before old turns start being dropped. A cheap
# proxy for a token count, and wrong in the safe direction for any tokenizer.
HISTORY_BUDGET_CHARS = 60_000
# One tool result is capped before it is stored: a page of text read by `os_perception` can be
# tens of thousands of characters and would otherwise eat the whole budget by itself.
TOOL_RESULT_CAP = 6_000
# How a capped result says it was capped. Read as well as written: a truncated `os_describe` is
# an incomplete list of actions, and the decider must not choose from a list it cannot see all of.
CUT_MARKER = "… (cut: "
# The desktop's model gateway (#673), where a turn's picked `<account>/<model>` can be sent.
GATEWAY_HOSTS = ("127.0.0.1:7460", "localhost:7460")


class ProviderError(Exception):
    """The API refused or could not be reached. The message is already redacted."""


def redact(text: Any, secrets: Any = ()) -> str:
    """Every string that leaves this module, minus anything that looks like the key."""
    out = text if isinstance(text, str) else str(text)
    for secret in secrets or ():
        if secret and len(secret) >= 8 and secret in out:
            out = out.replace(secret, "<redacted>")
    return out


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



def _tokens(value: Any) -> Optional[int]:
    return int(value) if isinstance(value, (int, float)) and not isinstance(value, bool) else None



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

    def __init__(self, config: Any, tools: Any, log: Optional[Any] = None,
                 opener: Optional[Any] = None) -> None:
        self.config = config
        self.tools = tools
        self._log = log or (lambda m: print("[%s] %s" % (self.label, m), file=sys.stderr))
        self._open = opener or urllib.request.urlopen
        self.messages: List[Dict[str, Any]] = []
        self._context: Optional[str] = None
        # What the person picked for this turn (#673): a model and an effort, used only when this
        # harness talks to the desktop's model gateway, where `<account>/<model>` means something.
        self._turn_model = ""
        self._turn_effort = ""

    def log(self, message: str) -> None:
        self._log(redact(message, self.config.secrets))

    def reset(self) -> None:
        self.messages = []

    def close(self) -> None:
        """The conversation is over: its bridge to the desktop's tools goes with it."""
        close = getattr(self.tools, "close", None)
        if close is not None:
            close()

    # ── what a harness may hook ─────────────────────────────────────────

    def user_content(self, turn: Turn) -> str:
        """What the model is sent as this turn's user message."""
        return turn.text

    def gateway_hosts(self) -> Tuple[str, ...]:
        """Where a turn's picked `<account>/<model>` means something."""
        return GATEWAY_HOSTS

    def begin(self, turn: Turn, schemas: List[Dict[str, Any]]) -> None:
        """Before the first step, with the tool schemas."""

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
        self._context = turn.context
        on_gateway = urlsplit(self.config.base_url).netloc in self.gateway_hosts()
        self._turn_model = turn.model if on_gateway else ""
        self._turn_effort = turn.effort if on_gateway else ""
        self.messages.append({"role": "user", "content": self.user_content(turn)})
        try:
            schemas = self.tools.as_openai_tools()
        except Exception as exc:
            schemas = []
            self.log("the desktop's tools are unavailable: %s" % exc)
            turn.emit("(the desktop's tool bridge is not answering, so this is a plain answer)\n\n")

        self.begin(turn, schemas)

        for step in range(self.config.max_steps):
            if turn.cancelled.is_set():
                turn.emit(("\n\n" if turn.said_anything else "") + "(stopped.)")
                return
            decision, step_schemas, tool_choice = self.pick(step, schemas)
            content, calls = self._stream(turn, step_schemas, tool_choice)
            self.stepped(step, decision, calls)
            message: Dict[str, Any] = {"role": "assistant", "content": content}
            if calls:
                message["tool_calls"] = [
                    {"id": c["id"], "type": "function",
                     "function": {"name": c["name"], "arguments": c["arguments"]}}
                    for c in calls
                ]
            self.messages.append(message)
            if not calls:
                self._trim()
                return
            self._run_tools(turn, calls)
            self._trim()

        turn.emit(("\n\n" if turn.said_anything else "")
                  + "(stopped after %d steps without finishing. Ask again, more narrowly, or "
                    "say /new to start over.)" % self.config.max_steps)

    def _run_tools(self, turn: Turn, calls: List[Dict[str, str]]) -> None:
        for call in calls:
            try:
                args = json.loads(call["arguments"]) if call["arguments"].strip() else {}
                if not isinstance(args, dict):
                    raise ValueError("arguments must be a JSON object")
            except ValueError as exc:
                # The model's own output was malformed. Told plainly, in the tool result, so the
                # next step can fix it — this is not a desktop failure and must not read like one.
                self.messages.append({
                    "role": "tool", "tool_call_id": call["id"], "name": call["name"],
                    "content": "the arguments were not valid JSON (%s); send them again as a "
                               "JSON object" % exc,
                })
                # A card, so the pane shows a call that was asked for and never ran; no trail
                # line, because nothing touched the desktop.
                turn.tool_start(call["id"], call["name"], "",
                                {"arguments": redact(call["arguments"][:4000], self.config.secrets)},
                                trail=False)
                turn.tool_end(call["id"], False, "not run: the arguments were not valid JSON")
                continue
            # The trail line and the card. The line names what was touched; the card holds the
            # arguments whole, a click away in the agent's own pane.
            turn.tool_start(call["id"], call["name"], tool_target(call["name"], args), args)
            if turn.cancelled.is_set():
                self.messages.append({
                    "role": "tool", "tool_call_id": call["id"], "name": call["name"],
                    "content": "not run: the person said /stop",
                })
                turn.tool_end(call["id"], False, "not run: stopped")
                continue
            text, is_error = self.tools.call(call["name"], args)
            self.messages.append(self._result(call["id"], call["name"], text, is_error))
            self._settle(turn, call["id"], text, is_error)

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
        if len(text) > TOOL_RESULT_CAP:
            text = text[:TOOL_RESULT_CAP] + "\n%s%d more characters)" % (
                CUT_MARKER, len(text) - TOOL_RESULT_CAP)
        return {"role": "tool", "tool_call_id": call_id, "name": name,
                "content": ("failed: " + text) if is_error else text}

    # ── one request ─────────────────────────────────────────────────────

    # ── one request ─────────────────────────────────────────────────────

    def _payload(self, schemas: List[Dict[str, Any]],
                 tool_choice: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
        body: Dict[str, Any] = {
            "model": self._turn_model or self.config.model,
            "messages": [{"role": "system", "content": self._system()}] + self.messages,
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
        if self.config.temperature is not None:
            body["temperature"] = self.config.temperature
        return body

    def _stream(self, turn: Turn, schemas: List[Dict[str, Any]],
                tool_choice: Optional[Dict[str, Any]] = None) -> Tuple[str, List[Dict[str, str]]]:
        """One model turn. Returns (text said, tool calls asked for)."""
        data = json.dumps(self._payload(schemas, tool_choice)).encode("utf-8")
        headers = {"Content-Type": "application/json", "Accept": "text/event-stream",
                   "User-Agent": "yantrik-%s/1.0" % self.label}
        if self.config.api_key:
            headers["Authorization"] = "Bearer %s" % self.config.api_key
        request = urllib.request.Request(self.config.endpoint, data=data, headers=headers,
                                         method="POST")

        try:
            response = self._open(request, timeout=self.config.request_timeout)
        except urllib.error.HTTPError as exc:
            raise ProviderError(self._http_sentence(exc)) from None
        except urllib.error.URLError as exc:
            raise ProviderError(redact(
                "could not reach %s: %s. Check the machine is online and that base_url in %s is "
                "right." % (self.config.host, exc.reason, self.config.source),
                self.config.secrets)) from None
        except _socket.timeout:
            raise ProviderError("%s did not answer within %ds."
                                % (self.config.host, int(self.config.request_timeout))) from None

        content = ""
        pending: Dict[Any, Dict[str, str]] = {}
        order: List[Any] = []
        usage: Optional[Dict[str, Any]] = None
        model = self.config.model
        try:
            for raw in response:
                if turn.cancelled.is_set():
                    break
                line = raw.decode("utf-8", "replace").strip() if isinstance(raw, bytes) else str(raw).strip()
                if not line or line.startswith(":"):
                    continue  # an SSE comment is a keep-alive
                if not line.startswith("data:"):
                    continue
                payload = line[5:].strip()
                if payload == "[DONE]":
                    break
                try:
                    event = json.loads(payload)
                except ValueError:
                    continue
                if not isinstance(event, dict):
                    continue
                if event.get("error"):
                    err = event["error"]
                    message = err.get("message") if isinstance(err, dict) else str(err)
                    raise ProviderError(redact("%s reported: %s" % (self.config.host, message),
                                               self.config.secrets))
                if isinstance(event.get("usage"), dict):
                    # The last chunk of a stream asked for it with include_usage; some servers
                    # send it anyway.
                    usage = event["usage"]
                if event.get("model"):
                    model = str(event["model"])
                for choice in (event.get("choices") or []):
                    delta = choice.get("delta") or {}
                    # Reasoning is the model talking to itself. It is not the answer, and in the
                    # text it reads as the mind rambling — so it goes beside the answer as a
                    # `thinking` event, which the pane folds away. `reasoning_content` is
                    # DeepSeek's field name for it.
                    thought = delta.get("reasoning_content")
                    if thought:
                        turn.thinking(redact(thought, self.config.secrets))
                    piece = delta.get("content")
                    if piece:
                        # Redacted before it is shown AND before it is stored: a model that
                        # echoes the Authorization header back would otherwise put the key in
                        # the history and send it on to every later request and any log of it.
                        piece = redact(piece, self.config.secrets)
                        turn.emit(piece)
                        content += piece
                    for call in (delta.get("tool_calls") or []):
                        index = call.get("index", len(order))
                        if index not in pending:
                            pending[index] = {"id": "", "name": "", "arguments": ""}
                            order.append(index)
                        slot = pending[index]
                        slot["id"] = _accrete(slot["id"], str(call.get("id") or ""))
                        fn = call.get("function") or {}
                        slot["name"] = _accrete(slot["name"], str(fn.get("name") or ""))
                        slot["arguments"] += str(fn.get("arguments") or "")
        finally:
            try:
                response.close()
            except Exception:
                pass

        if usage is not None:
            turn.usage(model=model, input_tokens=_tokens(usage.get("prompt_tokens")),
                       output_tokens=_tokens(usage.get("completion_tokens")))

        calls = []
        for position, index in enumerate(order):
            slot = pending[index]
            if not slot["name"]:
                continue  # a tool call with no name is nothing we can run
            slot["id"] = slot["id"] or "call_%d_%d" % (len(self.messages), position)
            calls.append(slot)
        return content, calls

    def _http_sentence(self, exc: urllib.error.HTTPError) -> str:
        """An HTTP failure as something the person can do something about."""
        try:
            body = exc.read(2000).decode("utf-8", "replace")
        except Exception:
            body = ""
        host, where, model = self.config.host, self.config.source, self.config.model
        code = exc.code
        if code == 401:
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

    def _trim(self) -> None:
        """Drop the oldest exchanges when the history gets long.

        Whole exchanges, from the front, and never leaving a `tool` message at the head with no
        assistant message asking for it — a history that starts mid-tool-call is rejected by the
        API, which turns a long conversation into a hard failure rather than a shorter one.
        """
        def size() -> int:
            return sum(len(json.dumps(m)) for m in self.messages)

        while size() > HISTORY_BUDGET_CHARS and len(self.messages) > 2:
            self.messages.pop(0)
            while self.messages and self.messages[0].get("role") in ("tool", "assistant"):
                self.messages.pop(0)

