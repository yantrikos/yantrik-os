"""`McpTools` against a fake `yos-mcp`.

The three things that are worth a test here are the three that cost something when they were
wrong somewhere else: a policy answer is not an error, a tool call may legitimately take four
minutes, and a bridge that dies should cost one tool call rather than the desktop.
"""

import os
import sys
import tempfile
import unittest

import support
from support import FAKE_MCP

from yantrik_harness import MCP_COMMAND, MCP_TIMEOUT, McpTools


def tools_for(scenario="normal", **kwargs):
    return McpTools("Test", "9.9", command=[sys.executable, FAKE_MCP, scenario],
                    log=lambda message: None, **kwargs)


class McpToolsTests(unittest.TestCase):
    def test_a_review_never_falls_back_to_ordinary_execution(self):
        from yantrik_harness import McpError
        tools = tools_for()
        tools._ensure = lambda: None
        seen = []
        def unsupported(method, params, timeout):
            seen.append(method)
            raise McpError("unsupported")
        tools._rpc = unsupported
        args = {"command": "printf sample"}
        self.assertFalse(tools.would_run("run_command", args))
        self.assertFalse(tools.asks_first("run_command", args))
        message, error = tools.call_unasked("run_command", args)
        self.assertTrue(error)
        self.assertIn("may have run", message)
        self.assertFalse(message.startswith("REFUSED"))
        self.assertEqual(seen, ["yantrik/wouldRun", "yantrik/wouldRun", "yantrik/callUnasked"])

    def test_a_real_tool_error_is_still_the_tools_answer(self):
        tools = tools_for()
        tools._ensure = lambda: None
        tools._rpc = lambda *a, **k: {"content": [{"type": "text", "text": "timed out"}], "isError": True}
        self.assertEqual(tools.call_unasked("run_command", {"command": "pwd"}), ("timed out", True))

    def test_only_an_explicit_boolean_counts(self):
        tools = tools_for()
        tools._ensure = lambda: None
        for answer in (None, {}, {"would_run": 1}, {"would_run": "true"}, {"would_run": True}):
            tools._rpc = lambda *a, **k: answer
            self.assertIs(tools.would_run("run_command", {"command":"pwd"}), isinstance(answer, dict) and answer.get("would_run") is True)
        # That a card would come up is said, never concluded from a no.
        for answer in (None, {}, {"would_run": False}, {"would_run": False, "asks": 1}, {"would_run": True}, {"would_run": False, "asks": True}):
            tools._rpc = lambda *a, **k: answer
            self.assertIs(tools.asks_first("run_command", {"command": "ls"}), isinstance(answer, dict) and answer.get("asks") is True)

    def test_the_desktop_publishes_its_tools_with_their_real_schemas(self):
        tools = tools_for()
        self.addCleanup(tools.close)
        listed = {t["name"]: t for t in tools.list()}
        self.assertIn("os_apps", listed)
        self.assertEqual(listed["os_act"]["inputSchema"]["required"], ["app", "action"])

    def test_the_name_on_the_approval_card_is_this_harness(self):
        # The bridge keeps clientInfo for one thing: the card's "says the caller" line. Without
        # it the person is asked to allow something by "an unnamed caller".
        tools = tools_for()
        self.addCleanup(tools.close)
        text, is_error = tools.call("os_apps", {})
        self.assertFalse(is_error)
        self.assertIn("asked by Test 9.9", text)

    def test_a_refusal_is_an_answer_and_is_not_flagged_as_an_error(self):
        # Hermes counted isError results and switched the whole desktop off after three. A
        # refusal means the machine ran, was healthy, and said no.
        tools = tools_for()
        self.addCleanup(tools.close)
        text, is_error = tools.call("os_act", {"app": "shell", "action": "forbidden"})
        self.assertFalse(is_error)
        self.assertTrue(text.startswith("REFUSED"))

    def test_a_real_failure_stays_flagged(self):
        tools = tools_for()
        self.addCleanup(tools.close)
        text, is_error = tools.call("os_act", {"app": "missing", "action": "open"})
        self.assertTrue(is_error)
        self.assertIn("not running", text)

    def test_a_tool_that_never_answers_becomes_a_sentence_not_a_hang(self):
        tools = tools_for("slow")
        self.addCleanup(tools.close)
        text, is_error = tools.call("os_perception", {}, timeout=0.5)
        self.assertTrue(is_error)
        self.assertIn("did not answer", text)

    def test_a_bridge_that_dies_costs_one_call_not_the_desktop(self):
        marker = os.path.join(tempfile.mkdtemp(prefix="fake-mcp-"), "restarted")
        tools = tools_for("crash", env={"FAKE_MCP_MARKER": marker})
        self.addCleanup(tools.close)
        tools.list()
        text, is_error = tools.call("os_apps", {})
        self.assertTrue(is_error, "the call that killed the bridge should say so: %r" % text)
        text, is_error = tools.call("os_apps", {})
        self.assertFalse(is_error, "the bridge was not restarted: %r" % text)
        self.assertIn("open: notes", text)

    def test_the_openai_shape_keeps_the_descriptions_the_bridge_wrote(self):
        tools = tools_for()
        self.addCleanup(tools.close)
        schemas = {t["function"]["name"]: t["function"] for t in tools.as_openai_tools()}
        self.assertEqual(schemas["os_act"]["description"], "Do one published action on one app.")
        self.assertEqual(schemas["os_act"]["parameters"]["required"], ["app", "action"])
        self.assertEqual({t["type"] for t in tools.as_openai_tools()}, {"function"})

    def test_a_tool_call_is_allowed_the_time_a_person_needs_to_answer_a_card(self):
        # An os_act above the ceiling waits for the person inside the bridge, a little over 270
        # seconds in the worst case. A client that gives up sooner cuts them off mid-decision.
        self.assertGreaterEqual(MCP_TIMEOUT, 280)
        self.assertEqual(MCP_COMMAND, "/opt/yantrik/bin/yos-mcp")

    def test_a_bridge_that_cannot_be_started_is_reported_rather_than_raised(self):
        tools = McpTools("Test", "1", command=["/definitely/not/here/yos-mcp"],
                         log=lambda message: None)
        self.addCleanup(tools.close)
        text, is_error = tools.call("os_apps", {})
        self.assertTrue(is_error)
        self.assertIn("could not be started", text)


if __name__ == "__main__":
    unittest.main()
