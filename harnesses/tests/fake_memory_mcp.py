#!/usr/bin/env python3
"""A stand-in for yantrikdb-mcp: the four memory tools (and one it must not offer a mind), kept in
the JSON file $FAKE_MEMORY_FILE so a server started per call still remembers. Every remember's
arguments are kept whole, so a test can see the provenance the harness stamped on them.

Like the real one (0.24), it leaves without answering when its stdin ends while a call is running:
the call is done, and nobody is told."""

import json
import os
import select
import sys
import uuid

STORE = os.environ.get("FAKE_MEMORY_FILE", "")


def load():
    try:
        with open(STORE, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return []


def save(rows):
    with open(STORE, "w", encoding="utf-8") as f:
        json.dump(rows, f)


TOOLS = [{"name": n, "description": "YantrikDB %s" % n,
          "inputSchema": {"type": "object", "properties": {}}}
         for n in ("remember", "recall", "forget", "correct", "think")]


def call(name, args):
    rows = load()
    if name == "remember":
        rid = uuid.uuid4().hex
        rows.append({"rid": rid, "text": args.get("text", ""), "args": args})
        save(rows)
        return json.dumps({"rid": rid, "status": "recorded"})
    if name == "recall":
        words = set(str(args.get("query", "")).lower().split())
        hits = [r for r in rows if words & set(r["text"].lower().split())]
        return json.dumps({"count": len(hits), "results": hits})
    if name == "forget":
        save([r for r in rows if r["rid"] != args.get("rid")])
        return json.dumps({"forgotten": 1})
    return json.dumps({"ok": True})


WORK_SECONDS = 0.2
buffer = b""


def more():
    """What has come on stdin, added to the buffer; False when stdin has ended."""
    global buffer
    piece = os.read(0, 65536)
    buffer += piece
    return bool(piece)


def lines():
    global buffer
    while True:
        while b"\n" in buffer:
            line, buffer = buffer.split(b"\n", 1)
            yield line.decode("utf-8").strip()
        if not more():
            return


for line in lines():
    if not line:
        continue
    msg = json.loads(line)
    if "id" not in msg:
        continue
    method = msg.get("method")
    if method == "initialize":
        result = {"protocolVersion": "2024-11-05", "capabilities": {"tools": {}},
                  "serverInfo": {"name": "fake-yantrikdb", "version": "0"}}
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        p = msg.get("params") or {}
        result = {"content": [{"type": "text", "text": call(p.get("name"), p.get("arguments") or {})}]}
        if select.select([0], [], [], WORK_SECONDS)[0] and not more():
            sys.exit(0)
    else:
        result = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}) + "\n")
    sys.stdout.flush()
