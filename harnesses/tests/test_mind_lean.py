"""What the Mind sends with a request (#2058): held to a size, to the bridge's own tools, and to losing none of them."""

import json
import os
import subprocess
import sys
import unittest
from pathlib import Path

import support  # noqa: F401  (puts the harness library on the path)

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "mind"))

import lean  # noqa: E402
import mind_memory  # noqa: E402
import yantrik_mind  # noqa: E402

BRIDGE = Path(__file__).resolve().parents[2] / "deploy" / "yantrik-os" / "yos-mcp"
# The rules and the everyday tools, as they go out before a word is said. At some four characters a token this is 3,400 tokens: two
# steps of an everyday request fit an account of 8,000 a minute. Over it: shorten words or move a tool to a group, not this number.
BUDGET = 13_600
# The memory server's tools: what each needs and takes (yantrik-mind, crates/mind-memory-mcp/src/server.rs).
MEMORY = {"recall": (["query"], ["query", "top_k", "namespace", "include"]),
          "remember": (["text"], ["text", "memory_type", "importance", "namespace", "domain", "source", "metadata"]),
          "forget": (["kind", "target"], ["kind", "target", "reason"]),
          "beliefs": (["query"], ["query", "limit"]), "explain": (["statement"], ["statement"])}
ASK = ('{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},'
       '"clientInfo":{"name":"t","version":"1"}}}\n{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}\n')


def bridge_tools(brief=True):
    env = {k: v for k, v in os.environ.items() if not k.startswith("YANTRIK_")}
    env.update(YANTRIK_AGENT_TOKEN="x", YOS_MCP_BRIEF="1" if brief else "0")
    out = subprocess.run([sys.executable, str(BRIDGE)], input=ASK, capture_output=True, text=True, timeout=60, env=env).stdout
    return [{"type": "function", "function": {"name": t["name"], "description": t["description"], "parameters": t["inputSchema"]}}
            for line in out.splitlines() for t in json.loads(line).get("result", {}).get("tools", [])]


def memory_tools():
    out = []
    for name, (needed, arguments) in MEMORY.items():
        tool = {"name": name, "description": "the engine's own long words " * 6, "inputSchema": {
            "type": "object", "required": needed, "properties": {a: {"type": "number" if a == "importance" else "string"} for a in arguments}}}
        out.append({"type": "function", "function": dict(mind_memory.MemoryDoor._described(tool), name=mind_memory.PREFIX + name)})
    return out


def names(tools):
    return [t["function"]["name"] for t in tools]


class LeanTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.all = bridge_tools() + memory_tools()

    def test_the_first_request_keeps_to_its_size(self):
        shown = lean.Lean().shown(self.all)
        size = len(yantrik_mind.system_text()) + len(json.dumps(shown, ensure_ascii=False))
        self.assertLessEqual(size, BUDGET)
        whole = len(yantrik_mind.system_text()) + len(json.dumps(bridge_tools(brief=False), ensure_ascii=False))
        self.assertGreater(whole, 2.5 * BUDGET, "the count sees what it was before")

    def test_every_tool_is_shown_or_can_be_asked_for(self):
        chat = lean.Lean()
        first = names(chat.shown(self.all))
        self.assertEqual(len(first), len(set(first)))
        for tool in names(self.all):
            self.assertTrue(tool in first or tool in lean._GROUP_OF, tool)
        for group in lean.GROUPS:
            text, wrong = chat.more({"group": group})
            self.assertFalse(wrong, text)
        self.assertEqual(sorted(names(chat.shown(self.all))), sorted(names(self.all) + [lean.MORE]))

    def test_a_group_names_only_tools_there_are(self):
        self.assertEqual(set(lean._GROUP_OF) - set(names(self.all)), set())
        self.assertIn("web_go", names(self.all))

    def test_the_everyday_tools_are_always_there_and_never_move(self):
        chat = lean.Lean()
        first = names(chat.shown(self.all))
        for tool in ("os_describe", "os_act", "os_apps", "os_screen", "run_command", "command_status", "web_go", "memory_recall",
                     "memory_remember", "memory_forget"):
            self.assertIn(tool, first)
        for tool in ("web_go", "new_agent", "run_sealed_command"):
            chat.called(tool)
        self.assertEqual(names(chat.shown(self.all))[:len(first)], first)

    def test_what_the_person_names_brings_its_tools(self):
        for words, tool in (("open https://example.org and tell me the price", "web_read"), ("what does this web page say?", "web_text"),
                            ("ask Hermes to write it", "new_agent"), ("do a git push", "run_command_with_reach")):
            chat = lean.Lean()
            chat.heard(words)
            self.assertIn(tool, names(chat.shown(self.all)), words)
        for words in ("add Dentist tomorrow at 15:00", "make a folder Taxes 2026", "turn the sound down to 30", "what did I decide about the car?"):
            chat = lean.Lean()
            first = names(chat.shown(self.all))
            chat.heard(words)
            self.assertEqual(names(chat.shown(self.all)), first, words)

    def test_calling_one_brings_the_rest_and_a_new_chat_starts_short(self):
        chat = lean.Lean()
        first = names(chat.shown(self.all))
        chat.called("web_go")
        self.assertIn("web_click", names(chat.shown(self.all)))
        chat.called("read_agent")
        self.assertIn("stop_agent", names(chat.shown(self.all)))
        chat.new_chat()
        self.assertEqual(names(chat.shown(self.all)), first)

    def test_a_wrong_group_is_told_the_right_ones(self):
        chat = lean.Lean()
        chat.shown(self.all)
        for asked in ({}, None, {"group": "everything"}, {"group": 3}):
            text, wrong = chat.more(asked)
            self.assertTrue(wrong and "web" in text, text)

    def test_a_tool_of_the_bridge_that_nobody_filed_is_shown(self):
        new = {"type": "function", "function": {"name": "os_new", "description": "x", "parameters": {}}}
        self.assertIn("os_new", names(lean.Lean().shown(self.all + [new])))

    def test_with_nothing_to_bring_there_is_no_more_tools(self):
        self.assertEqual(names(lean.Lean().shown(self.all[:3])), names(self.all[:3]))

    def test_the_engines_own_words_stand_when_its_tool_has_changed(self):
        tool = {"name": "recall", "description": "new words",
                "inputSchema": {"type": "object", "required": ["question"], "properties": {"question": {"type": "string"}}}}
        self.assertEqual(mind_memory.MemoryDoor._described(tool), {"description": "new words", "parameters": tool["inputSchema"]})

    def test_more_tools_asks_nothing_of_the_desktop_and_reads_nothing(self):
        calls = []

        class Desktop:
            def call(self, *a):
                calls.append(a)
                return "", False
        tools = mind_memory.MindTools(Desktop(), lambda c, t: None)
        tools.shown(self.all)
        self.assertEqual(tools.call(lean.MORE, {"group": "web"})[1], False)
        self.assertEqual((calls, tools._read), ([], False))
        tools.call("web_text", {})
        self.assertEqual((len(calls), tools._read), (1, True))


if __name__ == "__main__":
    unittest.main()
