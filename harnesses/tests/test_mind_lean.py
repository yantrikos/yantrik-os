"""What the Mind sends with a request (#2058): held to a size, to the bridge's own tools, and to losing none of them."""

import io
import json
import os
import subprocess
import sys
import unittest
import urllib.error
from pathlib import Path

import support  # noqa: F401  (puts the harness library on the path)
from support import recording_turn, said

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "mind"))

import lean  # noqa: E402
import mind_memory  # noqa: E402
import yantrik_mind  # noqa: E402

BRIDGE = Path(__file__).resolve().parents[2] / "deploy" / "yantrik-os" / "yos-mcp"
# The rules and the everyday tools, as they go out before a word is said. At some four characters a token this is 3,400 tokens: two
# steps of an everyday request fit an account of 8,000 a minute. Over it: shorten words or move a tool to a group, not this number.
# `web_search` and `web_fetch` (#2049, web 3b) are always shown and cost some 700 of these; `command_input` and `command_kill` (600) moved
# to a group of their own (`running`) to make the room, as the sentence above says. The number is the same.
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

    def test_the_manifest_says_what_the_first_request_needs(self):
        manifest = (Path(__file__).resolve().parents[1] / "mind" / "harness.yaml").read_text(encoding="utf-8")
        said = int(next(line for line in manifest.splitlines() if line.startswith("request_tokens:")).split(":")[1])
        self.assertGreaterEqual(said, BUDGET // 3.4, "words and JSON come to some 3.4 to 4 characters a token")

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

    def test_the_two_web_tools_are_in_no_group_so_every_chat_has_them_from_its_first_request(self):
        """#2049, web 3b: `web_search` and `web_fetch` are always shown, never behind `more_tools`, and the bridge's list has them."""
        for tool in ("web_search", "web_fetch"):
            self.assertIn(tool, names(self.all))
            self.assertNotIn(tool, lean._GROUP_OF)
            self.assertIn(tool, names(lean.Lean().shown(self.all)))

    def test_typing_into_and_stopping_a_running_command_stand_in_a_group_the_words_bring(self):
        """The room `web_search` and `web_fetch` need (#2049): two tools that are asked for seldom stand behind `more_tools`."""
        for tool in ("command_input", "command_kill"):
            self.assertEqual(lean._GROUP_OF[tool], "running")
            self.assertNotIn(tool, names(lean.Lean().shown(self.all)))
        for words in ("it is still running, press ctrl-c", "kill it please", "cancel the command"):
            chat = lean.Lean()
            chat.heard(words)
            self.assertIn("command_kill", names(chat.shown(self.all)), words)
        chat = lean.Lean()
        chat.heard("what is the weather?")
        self.assertNotIn("command_kill", names(chat.shown(self.all)))

    def test_a_group_names_only_tools_there_are(self):
        self.assertEqual(set(lean._GROUP_OF) - set(names(self.all)), set())
        self.assertIn("web_go", names(self.all))

    def test_the_everyday_tools_are_always_there_and_never_move(self):
        chat = lean.Lean()
        first = names(chat.shown(self.all))
        for tool in ("os_describe", "os_act", "os_apps", "os_screen", "run_command", "command_status", "web_go", "web_search", "web_fetch", "memory_recall",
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

    def test_a_commands_hint_brings_the_tool_it_names_and_the_shells_own_list_brings_none(self):
        hint = "No such file. That folder is hidden from commands: run_command_with_reach can see it."
        for tool, there in (("run_command", True), ("os_describe", False)):
            class Desktop:
                def call(self, *a):
                    return hint, False
            tools = mind_memory.MindTools(Desktop(), lambda c, t: None)
            tools.call(tool, {})
            self.assertEqual("run_command_with_reach" in names(tools.shown(self.all)), there, tool)

    def test_a_refusal_counts_once_and_only_for_a_hidden_tool(self):
        chat = lean.Lean()
        chat.shown(self.all)
        refusal = "attempted to call tool '%s' which was not in request.tools"
        self.assertFalse(chat.refused(refusal % "os_act") or chat.refused(refusal % "made_up") or chat.refused("too many requests"))
        self.assertEqual(chat.refused(refusal % "memory_explain"), "origin")
        chat.more({"group": "origin"})
        self.assertEqual(chat.refused(refusal % "memory_explain"), "", "it is on the list: asking again would change nothing")

    def test_forget_says_what_is_true(self):
        self.assertIn("not erased", mind_memory.IN_FEW_WORDS["forget"][0])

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


class StrictProvider:
    """Groq's way: a model that calls what was not on the list is refused, before the stream or in the middle of it."""

    def __init__(self, tool, in_stream):
        self.tool, self.in_stream, self.sent, self.heard = tool, in_stream, [], ""

    def __call__(self, request, timeout=None):
        body = json.loads(request.data)
        self.sent.append(names(body.get("tools") or []))
        self.heard += request.data.decode()
        last = body["messages"][-1]
        if last["role"] == "tool" and last.get("name") != lean.MORE:
            frames = [{"choices": [{"delta": {"content": "I noted it on Tuesday."}, "finish_reason": "stop"}]}]
        elif self.tool in self.sent[-1]:
            call = {"index": 0, "id": "c1", "function": {"name": self.tool, "arguments": "{}"}}
            frames = [{"choices": [{"delta": {"tool_calls": [call]}, "finish_reason": "tool_calls"}]}]
        else:
            error = {"error": {"message": "Tool call validation failed: attempted to call tool '%s' which was not in request.tools" % self.tool,
                               "type": "invalid_request_error", "code": "tool_use_failed"}}
            if not self.in_stream:
                raise urllib.error.HTTPError(request.full_url, 400, "Bad Request", {}, io.BytesIO(json.dumps(error).encode()))
            frames = [{"choices": [{"delta": {"content": "Let me look. "}}]}, error]
        return io.BytesIO(b"".join(b"data: " + json.dumps(f).encode() + b"\n\n" for f in frames) + b"data: [DONE]\n\n")


class AskedAgain(unittest.TestCase):
    def ask(self, tool, in_stream, offered):
        class Config(yantrik_mind.FrontConfig):
            def reload(self):
                self.base_url, self.api_key = "http://127.0.0.1:7460/v1", "ygw-" + "0" * 64

        class Tools(mind_memory.MindTools):
            def as_openai_tools(self):
                return offered
        done = []

        class Desktop:
            def call(self, name, *a):
                done.append(name)
                return "fine", False
        provider = StrictProvider(tool, in_stream)
        front = yantrik_mind.MindFront(Config("/nowhere"), Tools(Desktop(), lambda c, t: None), log=lambda m: None, opener=provider)
        turn, recorder = recording_turn("what do you make of it?")
        front._thought = "an earlier step's"
        try:
            front.answer(turn)
        except yantrik_mind.ProviderError as exc:
            return provider, done, str(exc)
        self.said = said(recorder)
        return provider, done, ""

    def test_a_refused_hidden_tool_joins_the_list_and_the_step_goes_on(self):
        offered = bridge_tools() + memory_tools()
        for in_stream in (False, True):
            provider, done, error = self.ask("read_agent", in_stream, offered)
            self.assertEqual((error, done), ("", ["read_agent"]), in_stream)
            self.assertEqual([("read_agent" in n) for n in provider.sent], [False, True, True], "asked again once, with its group")
            self.assertEqual(self.said.count("Let me look."), int(in_stream), "what was said stands once")
            self.assertNotIn("an earlier step's", provider.heard, "nobody else's thinking goes along")

    def test_a_tool_there_is_not_ends_as_before(self):
        provider, done, error = self.ask("made_up", True, bridge_tools())
        self.assertTrue(error and not done)
        self.assertLessEqual(len(provider.sent), 2)


if __name__ == "__main__":
    unittest.main()
