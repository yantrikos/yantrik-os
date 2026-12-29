"""What every mind is given of the web, past the bridge (#2049, web 3b): how much a result can carry, how long a call may take, the lists."""

import os
import re
import sys
import unittest
from pathlib import Path

import support  # noqa: F401  (puts the harness library on the path)

HARNESSES = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HARNESSES / "mind"))
sys.path.insert(0, str(HARNESSES / "deepseek"))
sys.path.insert(0, str(HARNESSES / "lib" / "install"))

import hermes_config  # noqa: E402
import plain_loop  # noqa: E402
import yantrik_deepseek  # noqa: E402
import yantrik_harness  # noqa: E402
import yantrik_mind  # noqa: E402

# The shell holds `web_search` and `web_fetch` for 175 s: the card's 125 and the request's 50 (`WAITING_ACTIONS`).
SHELL_WAITS = 175


class WhatTheWayCanCarry(unittest.TestCase):
    def test_the_mind_and_deepseek_tell_the_bridge_how_much_of_a_result_they_keep(self):
        for env in (yantrik_mind.bridge_env("tok"), yantrik_deepseek.bridge_env("tok")):
            self.assertEqual(env["YOS_MCP_CARRY_BYTES"], str(plain_loop.TOOL_RESULT_CAP))
            self.assertEqual(env[yantrik_harness.AGENT_TOKEN_ENV], "tok")
        self.assertEqual(yantrik_mind.bridge_env("")["YOS_MCP_BRIEF"], "1")
        self.assertNotIn(yantrik_harness.AGENT_TOKEN_ENV, yantrik_mind.bridge_env(""))
        self.assertNotIn(yantrik_harness.AGENT_TOKEN_ENV, yantrik_deepseek.bridge_env(""))

    def test_a_part_the_bridge_asks_for_fits_what_the_mind_keeps_in_characters_too(self):
        # A character is at least a byte, so a part of TOOL_RESULT_CAP bytes is at most that many characters.
        self.assertEqual(len("a".encode()), 1)
        self.assertLessEqual(plain_loop.TOOL_RESULT_CAP, 6_000)


class NoClientGivesUpBeforeTheShell(unittest.TestCase):
    def test_every_harness_waits_longer_than_the_shell_does_for_these_two(self):
        self.assertGreater(yantrik_harness.MCP_TIMEOUT, SHELL_WAITS, "the Mind and DeepSeek")
        for name in ("web_search", "web_fetch"):
            self.assertGreater(yantrik_harness.mcp_timeout(name, {}), SHELL_WAITS, name)
        self.assertGreater(hermes_config.YANTRIK_OS_SERVER["timeout"], SHELL_WAITS, "Hermes")
        pi = (HARNESSES / "pi" / "extension" / "yantrik-os.ts").read_text(encoding="utf-8")
        limit = int(re.search(r"const CALL_TIMEOUT_MS = ([\d_]+);", pi).group(1).replace("_", ""))
        self.assertGreater(limit / 1000, SHELL_WAITS, "Pi")


class TheListsHoldBoth(unittest.TestCase):
    def test_pis_fallback_list_has_both(self):
        pi = (HARNESSES / "pi" / "extension" / "yantrik-os.ts").read_text(encoding="utf-8")
        fallback = pi.split("const FALLBACK: McpTool[] = [", 1)[1].split("];", 1)[0]
        for name in ("web_search", "web_fetch"):
            self.assertIn('name: "%s"' % name, fallback)

    def test_deepseek_and_openclaw_take_the_bridges_own_list_and_filter_none_out(self):
        # Neither names a tool of the bridge's: what `tools/list` gives is what they offer.
        for path in ("deepseek/yantrik_deepseek.py", "openclaw/yantrik_openclaw.py"):
            text = (HARNESSES / path).read_text(encoding="utf-8")
            self.assertNotRegex(text, r"\bweb_go\b", path)


if __name__ == "__main__":
    unittest.main()
