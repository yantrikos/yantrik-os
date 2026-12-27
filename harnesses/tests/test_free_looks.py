"""Looking costs the person nothing (#2028): a command that only looks is handed back once where it would raise a card."""

import contextlib
import io
import json
import runpy
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

HARNESSES = Path(__file__).resolve().parents[1]
for part in ("lib", "mind", "tests"):
    sys.path.insert(0, str(HARNESSES / part))

import free_looks  # noqa: E402
import yantrik_mind  # noqa: E402
from plain_loop import PlainLoop, capped  # noqa: E402
from test_diligence import call  # noqa: E402
from test_mind_front import frame  # noqa: E402
from test_mind_round2 import Config, DONE, Refusing, Tools, paired, recording_turn, text_frames  # noqa: E402

LS = "ls -la ~/stuff && du -sh ~/stuff"


class PrintedLook(unittest.TestCase):
    def printed(self, result):
        act = runpy.run_path(str(HARNESSES.parent / "deploy/yantrik-os/yos"))["cmd_act"]
        answer = dict(result=result, accepted=True, settled=True, state={"irrelevant": "x" * 5000})
        output = io.StringIO()
        with patch.dict(act.__globals__, start_framework_app=lambda *a: None,
                        declared_types=lambda *a: {"path": "string"}, request=lambda *a, **k: answer):
            with contextlib.redirect_stdout(output):
                act(["shell", "files_look", "path=~/Documents", "--no-ask"])
        shown = output.getvalue()
        self.assertLessEqual(len(shown), 5500)
        self.assertEqual(capped("os_act", shown), shown)
        self.assertEqual(len(shown.splitlines()), 2)
        return json.loads(shown.splitlines()[1])

    def test_all_names_and_counts_survive_the_real_mind_cut(self):
        rows = [dict(name=f"Übung सूची {i}.txt", date="2026-12-25 10:00", size=121, kind="text",
                     text="üवा" * 40, truncated=True) for i in range(40)]
        rows[0]["name"] += "\u2028\u0085\u202e"
        result = dict(entries=rows, counts=dict(more=30, hidden=2, partial=True), kind="directory", path="~/Docs")
        answer = self.printed(result)
        self.assertEqual([r["name"] for r in answer["entries"]], [r["name"] for r in rows])
        self.assertEqual(list(answer)[0], "counts")
        for key, value in result["counts"].items():
            self.assertEqual(answer["counts"][key], value)
        self.assertTrue(all("date" in row for row in answer["entries"]))
        self.assertIn("text", answer["entries"][0])
        for row in rows:
            row["name"] = "x" * 250
        answer = self.printed(result)
        self.assertEqual(len(answer["entries"]) + answer["counts"]["more"], 70)
        self.assertTrue(all(r == {"name": "x" * 250} for r in answer["entries"]))

    def test_a_long_single_preview_says_where_the_rest_is(self):
        text = 'ü"\n' * 4000
        answer = self.printed(dict(text=text, kind="text", name="one"))
        self.assertTrue(text.startswith(answer["text"]))
        self.assertTrue(answer["truncated"])
        self.assertIn("editor.read", answer["rest"])


class Desk(Tools):
    """A desktop that says whether a call would raise a card."""

    def __init__(self, asks):
        super().__init__(size=10)
        self.asks, self.asked = asks, []

    def asks_first(self, name, arguments):
        self.asked.append(arguments.get("command"))
        return self.asks


def many(commands, step):
    return [frame({"tool_calls": [{"index": i, "id": "m%d_%d" % (step, i), "type": "function",
                                   "function": {"name": "run_command", "arguments": json.dumps({"command": c})}}]})
            for i, c in enumerate(commands)] + [DONE]


class OnlyLooks(unittest.TestCase):
    def test_what_only_shows_names_and_contents(self):
        # The first four were sent by the Mind in the runs of 26 December.
        for command in (LS, "ls -la ~/a && find ~/a -type f | head -50",
                        "cd ~/a && ls -la && echo '--- draft.txt ---' && cat draft.txt && file photo.ppm && head -c 200 photo.ppm | xxd | head -5",
                        'cd ~/a && ls -la && for f in a.txt b.txt; do echo "== $f =="; head -c 300 "$f"; echo; done && file photo.ppm',
                        "ls ~/a 2>/dev/null || true", "cat notes.txt 2>&1", "\nls\n", "find . -name '*.txt'", "ls -la /home/maya/a | grep draft",
                        "du -sh ~/a | tail -1; ls ~/a", "grep x a || cat a"):
            self.assertTrue(free_looks.only_looks(command), command)

    def test_what_does_anything_else_runs_as_it_always_did(self):
        for command in ("rm -r ~/a", "ls && rm a", "cat a > b", "cat a >> b", "find . -name x -delete", "find . -exec rm {} ;", "ls $(rm a)",
                        "cat `x`", "python3 a.py", "ls | xargs rm", "sudo ls /root", "cd ~/a", "echo hi", "", "   ", None, 7, ["ls"],
                        "grep -r plumber ~", "cat <(rm a)", "ls & rm a", "head a | tee b", "sort -o a a", "ls -la; do rm a",
                        # and what the free ways cannot show
                        "cat /proc/meminfo", "ls /etc", "ls ~ /etc", "tail '/var/log/syslog'", "du -sh ~", "file a", "wc -l a",
                        "grep -r plumber ~/Documents | head -20", "du -sh ~/* | sort -h | tail -5", "wc -l *.txt |tail -1"):
            self.assertFalse(free_looks.only_looks(command), command)


class HandedBack(unittest.TestCase):
    class Free(PlainLoop):
        looks_free = True

        def _system(self):
            return "SYS"

    def run_it(self, commands, asks=True, kind=None, tools=None):
        script = [call("run_command", {"command": c}, "c%d" % i) if isinstance(c, str) else many(c, i) for i, c in enumerate(commands)]
        script.append(text_frames("done"))
        opener, tools = Refusing(script), tools or Desk(asks)
        loop = (kind or self.Free)(Config(), tools, log=lambda m: None, opener=opener)
        loop.answer(recording_turn("Clean up the folder ~/stuff.")[0])
        self.assertTrue(paired(loop.messages))
        return loop, tools, [m["content"] for m in loop.messages if m.get("role") == "tool"]

    def test_once_and_then_the_person_is_asked(self):
        _, tools, said = self.run_it([LS, LS])
        self.assertEqual(said[0], free_looks.HANDED_BACK)
        self.assertEqual(tools.calls, [("run_command", {"command": LS})])
        self.assertEqual(len(tools.asked), 1)

    def test_the_words_after_the_names_are_free_too(self):
        cat = "cd ~/stuff && cat draft.txt && head -c 200 photo.ppm"
        _, tools, said = self.run_it([LS, cat, cat])
        self.assertEqual([s == free_looks.HANDED_BACK for s in said], [True, True, False])
        self.assertEqual(([c for _, c in tools.calls], len(tools.asked)), ([{"command": cat}], 1))

    def test_it_ends_after_two_steps(self):
        _, tools, _ = self.run_it(["ls ~/a", "ls ~/b", "ls ~/c", "ls ~/d"])
        self.assertEqual([c["command"] for _, c in tools.calls], ["ls ~/c", "ls ~/d"])

    def test_all_looks_of_the_step_and_nothing_else_of_it(self):
        _, tools, said = self.run_it([["make test", "ls ~/a", "ls ~/b", "cat ~/c.txt"], "ls ~/b"])
        self.assertEqual([c for _, c in tools.calls], [{"command": "make test"}, {"command": "ls ~/b"}])
        self.assertEqual([s == free_looks.HANDED_BACK for s in said], [False, True, True, True, False])
        self.assertEqual(len(tools.asked), 1, "the desktop is asked once")

    def test_not_where_it_runs_without_a_card(self):
        _, tools, _ = self.run_it([LS, LS], asks=False)
        self.assertEqual((len(tools.calls), len(tools.asked)), (2, 1), "and is not asked again")

    def test_not_a_command_that_does_something(self):
        _, tools, _ = self.run_it(["make test"])
        self.assertEqual((len(tools.calls), tools.asked), (1, []))

    def test_not_where_the_desktop_cannot_say(self):
        _, tools, _ = self.run_it([LS], tools=Tools(size=10))
        self.assertEqual(len(tools.calls), 1)

    def test_a_new_request_begins_again(self):
        loop, tools, _ = self.run_it([LS])
        loop._open.script = [call("run_command", {"command": LS}, "d1"), text_frames("done")]
        loop.answer(recording_turn("And the other one?")[0])
        self.assertEqual((len(tools.asked), tools.calls), (2, []))

    def test_the_mind_does_and_other_loops_do_not(self):
        self.assertEqual((yantrik_mind.MindFront.looks_free, PlainLoop.looks_free), (True, False))
        plain = type("Plain", (self.Free,), {"looks_free": False})
        self.assertEqual(len(self.run_it([LS], kind=plain)[1].calls), 1)

    def test_it_is_told_that_clean_up_does_not_say_what_may_go(self):
        # With free looks and without this line it tried to delete what it had judged useless, once all four files (26 December).
        self.assertIn("before they answer", next(l for l in yantrik_mind.system_text().splitlines() if "Clean up" in l))

    def test_every_way_it_names_is_one_the_desktop_has(self):
        root = HARNESSES.parent
        shell = (root / "crates/yantrik-ui/src/control_files.rs").read_text(encoding="utf-8")
        editor = (root / "apps/text-editor/src/intents/documents.rs").read_text(encoding="utf-8")
        for source, act, arguments in ((shell, "files_look", ("path",)), (shell, "files_list", ("path",)),
                                       (shell, "files_find", ("words", "path")), (editor, "open", ("path",))):
            self.assertIn('"%s"' % act, source)
            for argument in arguments:
                self.assertIn('"%s"' % argument, source)
                self.assertRegex(free_looks.HANDED_BACK, r"\b%s\b[^;.]*\b%s\b" % (act, argument))


if __name__ == "__main__":
    unittest.main()
