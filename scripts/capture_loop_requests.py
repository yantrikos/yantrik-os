#!/usr/bin/env python3
"""Captures what the shared loop (`harnesses/lib/plain_loop.py`) really sends, for the gateway's replay tests (#2110).

It runs the Mind's front (the real `MindFront` and loop) against the scripted upstream of `harnesses/tests/fake_openai.py`, and writes
the request bodies the upstream saw as the four fixtures in `crates/yantrik-gateway/src/messages/fixtures/`: a file handed over and then
one more message, sixteen large results in one turn, twelve turns with a large result each, and `web_go` in the middle of a turn. A
long run of filler in a result is stored as `{{FILL:n}}`; the replay puts it back.

    python3 scripts/capture_loop_requests.py [output-directory]

No key, no network: nothing here leaves the machine.
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "harnesses" / "tests")]

import support  # noqa: E402,F401 — puts the harness on sys.path
from mind_rig import ChatRig  # noqa: E402
from test_mind_handed_files import PDF  # noqa: E402

FILL = "lorem ipsum dolor sit amet "
MODEL = "anthropic/claude-sonnet-5-6"
OPTIONS = {"model": MODEL, "effort": "medium"}
FIXTURES = ROOT / "crates" / "yantrik-gateway" / "src" / "messages" / "fixtures"


def stored(body):
    """The body as a fixture keeps it: a long filler is `{{FILL:n}}`."""
    text = json.dumps(body, ensure_ascii=False)
    return json.loads(re.sub(r"(?:%s){6,}" % re.escape(FILL), lambda m: "{{FILL:%d}}" % len(m.group(0)), text))


class Capture(ChatRig):
    desktop_tools = ("os_apps", "read_page", "web_go", "more_tools_stub")
    tool_result = FILL * 400

    def runTest(self):
        pass

    def read(self, pages, text, **ask):
        return self.ask(text, script=[("read_page", {"page": p}) for p in pages] + ["done"], options=OPTIONS, **ask)

    def handed_file(self):
        self.ask("what is in it?", options=dict(OPTIONS, attachments=[PDF]), script=[("read_page", {"page": 1}), "it is a report"])
        self.ask("and who wrote it?", script=["the author"], options=OPTIONS)

    def sixteen_results(self):
        self.read(range(16), "read it all")

    def twelve_turns(self):
        for i in range(12):
            self.ask("question %d" % i, script=[("read_page", {"page": i}), "answer %d" % i], options=OPTIONS)

    def web_go_midway(self):
        # `web_go` leads the web group: calling it brings the rest of the group onto the list for the next step.
        self.ask("open it", script=[("os_apps", {"page": 0}), ("web_go", {"page": 1}), ("web_read", {"page": 2}), "opened"], options=OPTIONS)


class WebCapture(Capture):
    desktop_tools = ("os_apps", "read_page", "web_go", "web_read", "web_text")


def capture(out):
    out.mkdir(parents=True, exist_ok=True)
    for name in ("handed_file", "sixteen_results", "twelve_turns", "web_go_midway"):
        rig = (WebCapture if name == "web_go_midway" else Capture)()
        rig.setUp()
        try:
            getattr(rig, name)()
            bodies = [stored(b) for b in rig.upstream.bodies]
        finally:
            rig.doCleanups()
        (out / ("%s.json" % name)).write_text(json.dumps(bodies, ensure_ascii=False, separators=(",", ":")))
        print("%s: %d requests" % (name, len(bodies)))


if __name__ == "__main__":
    capture(Path(sys.argv[1]) if len(sys.argv) > 1 else FIXTURES)
