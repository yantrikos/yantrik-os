"""A capturing OpenAI-compatible upstream for measuring Pi (#1402): it refuses (413) a request over
`limit` tokens (the body at 4 bytes a token), stops an answer at the request's `max_tokens` with
`finish_reason: "length"` (a stub that answered whatever it was asked hid a Pi that asked for ONE
token), and answers a user message containing USE_TOOL with a call of `memory_recall`."""

import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ANSWER = "Noted. " + "This is a short answer about the topic. " * 8


class Upstream:
    def __init__(self, limit=8000):
        self.limit = limit
        self.log = []
        # Replies to play in order, one a request, before the usual answer (#2066): a str is words; a (name, arguments) is
        # a call, and a dict {"calls": [(name, arguments), ...]} is several. Every request body is kept in `bodies`.
        self.script = []
        self.bodies = []
        outer = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_POST(self):
                raw = self.rfile.read(int(self.headers.get("content-length", 0)))
                outer.answer(self, json.loads(raw), -(-len(raw) // 4))

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = "http://127.0.0.1:%d/v1" % self.server.server_address[1]

    def stop(self):
        self.server.shutdown()
        self.server.server_close()

    def answer(self, h, body, tokens):
        messages = body.get("messages", [])
        self.bodies.append(body)
        if self.script:
            return self.play(h, self.script.pop(0))
        text = json.dumps(messages).lower()
        summary = "context summarization assistant" in text or "<conversation>" in text
        asked = body.get("max_tokens") or body.get("max_completion_tokens")
        row = {"tokens": tokens, "max_tokens": asked, "summary": summary}
        self.log.append(row)
        if tokens > self.limit:
            row["status"] = 413
            out = json.dumps({"error": {"message": "Limit %d, Requested %d" % (self.limit, tokens), "code": "rate_limit_exceeded"}}).encode()
            h.send_response(413)
            h.send_header("content-type", "application/json")
            h.send_header("content-length", str(len(out)))
            h.end_headers()
            h.wfile.write(out)
            return
        row["status"] = 200
        last_user = next((m for m in reversed(messages) if m.get("role") == "user"), {})
        want_tool = (not summary and "USE_TOOL" in json.dumps(last_user) and messages[-1].get("role") == "user"
                     and any(t.get("function", {}).get("name") == "memory_recall" for t in body.get("tools") or []))
        reply = ANSWER
        finish = "stop"
        if asked is not None and len(reply) // 4 > asked:
            reply, finish = reply[: asked * 4], "length"
        row["finish"] = "tool_calls" if want_tool else finish
        delta = ({"role": "assistant", "content": None, "tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": "memory_recall", "arguments": json.dumps({"query": "x"})}}]}
                 if want_tool else {"role": "assistant", "content": reply})
        h.send_response(200)
        h.send_header("content-type", "text/event-stream")
        h.end_headers()
        usage = {"prompt_tokens": tokens, "completion_tokens": max(1, len(reply) // 4), "total_tokens": tokens + len(reply) // 4}
        for chunk in ({"choices": [{"index": 0, "delta": delta, "finish_reason": None}]},
                      {"choices": [{"index": 0, "delta": {}, "finish_reason": row["finish"]}], "usage": usage}):
            h.wfile.write(("data: " + json.dumps(dict(chunk, id="x", object="chat.completion.chunk", model=body.get("model"))) + "\n\n").encode())
        h.wfile.write(b"data: [DONE]\n\n")

    def stream(self, h, reply):
        """Words in several chunks: {"pieces": [...], "before": fn}, with `fn(i)` called before piece i is sent (a test that watches what the
        person has seen so far, or presses Stop, between two pieces of one reply)."""
        self.log.append({"status": 200, "scripted": True})
        h.send_response(200)
        h.send_header("content-type", "text/event-stream")
        h.end_headers()
        for i, piece in enumerate(reply["pieces"]):
            if reply.get("before"):
                reply["before"](i)
            chunk = {"choices": [{"index": 0, "delta": {"role": "assistant", "content": piece}, "finish_reason": None}]}
            h.wfile.write(("data: " + json.dumps(dict(chunk, id="x", object="chat.completion.chunk")) + "\n\n").encode())
            h.wfile.flush()
        chunk = {"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}
        h.wfile.write(("data: " + json.dumps(dict(chunk, id="x", object="chat.completion.chunk")) + "\n\ndata: [DONE]\n\n").encode())

    def play(self, h, reply):
        """One scripted reply, streamed as the API does."""
        if isinstance(reply, tuple):
            reply = {"call": reply}
        if isinstance(reply, dict) and "status" in reply:
            # An error of the provider, as the API sends one: {"status": 503}.
            out = json.dumps({"error": {"message": reply.get("message", "busy"), "code": "server_error"}}).encode()
            self.log.append({"status": reply["status"], "scripted": True})
            h.send_response(reply["status"])
            h.send_header("content-type", "application/json")
            h.send_header("content-length", str(len(out)))
            h.end_headers()
            h.wfile.write(out)
            return
        if isinstance(reply, dict) and "pieces" in reply:
            return self.stream(h, reply)
        calls = [] if isinstance(reply, str) else reply.get("calls") or [reply["call"]]
        delta = ({"role": "assistant", "content": reply} if isinstance(reply, str) else
                 {"role": "assistant", "content": None, "tool_calls": [
                     {"index": i, "id": "call_%d_%d" % (len(self.bodies), i), "type": "function",
                      "function": {"name": name, "arguments": arguments if isinstance(arguments, str) else json.dumps(arguments)}}
                     for i, (name, arguments) in enumerate(calls)]})
        self.log.append({"status": 200, "scripted": True})
        h.send_response(200)
        h.send_header("content-type", "text/event-stream")
        h.end_headers()
        for chunk in ({"choices": [{"index": 0, "delta": delta, "finish_reason": None}]},
                      {"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls" if calls else "stop"}]}):
            h.wfile.write(("data: " + json.dumps(dict(chunk, id="x", object="chat.completion.chunk")) + "\n\n").encode())
        h.wfile.write(b"data: [DONE]\n\n")
