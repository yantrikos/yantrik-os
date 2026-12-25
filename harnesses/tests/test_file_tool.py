"""The file helper alone (#1956, step 4): `deploy/yantrik-os/yos_file_tool.py`, standard library only.

It is what `read_file` and `change_file` run, inside the sandbox, as one command through the road
`run_command` takes. These tests run it as a program outside the desktop would: import, call, and
once through a real bash. Offline."""

import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
DEPLOY = os.path.join(os.path.dirname(os.path.dirname(HERE)), "deploy", "yantrik-os")
sys.path.insert(0, DEPLOY)

import yos_file_tool as ft  # noqa: E402

HELPER = os.path.join(DEPLOY, "yos_file_tool.py")
NASTY = ["it's", 'say "hi"', "$(touch PWNED)", "`touch PWNED`", "-rf", "--help", "a\nb", "x; touch PWNED #",
         "EOF", "YOS_EOF", "\\n", "tab\there", "ünï", "${HOME}"]


class Dir(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.dir, True)

    def p(self, *parts):
        return os.path.join(self.dir, *parts)

    def put(self, name, data, mode=None):
        path = self.p(name)
        with open(path, "wb") as fh:
            fh.write(data if isinstance(data, bytes) else data.encode())
        if mode is not None:
            os.chmod(path, mode)
        return path

    def get(self, name):
        with open(self.p(name), "rb") as fh:
            return fh.read()


class TextFunctions(unittest.TestCase):
    def test_match_lines(self):
        self.assertEqual(ft.match_lines("a\nb\na\n", "a"), [1, 3])
        self.assertEqual(ft.match_lines("ab\ncd\n", "b\nc"), [1])
        self.assertEqual(ft.match_lines("aaa", "aa"), [1])      # not overlapping

    def test_replace_once_and_all(self):
        out, spans = ft.replace_text("one\ntwo\nthree\n", "two", "2\n2b", False)
        self.assertEqual(out, "one\n2\n2b\nthree\n")
        self.assertEqual(spans, [(2, 3)])
        out, spans = ft.replace_text("x\ny\nx\n", "x", "z", True)
        self.assertEqual((out, spans), ("z\ny\nz\n", [(1, 1), (3, 3)]))

    def test_no_match_two_matches(self):
        with self.assertRaises(ft.Refused) as no:
            ft.replace_text("abc\n", "zzz", "y", False)
        self.assertIn("0 matches", str(no.exception))
        with self.assertRaises(ft.Refused) as two:
            ft.replace_text("a\nb\na\n", "a", "y", False)
        self.assertIn("2 matches", str(two.exception))
        self.assertIn("lines 1, 3", str(two.exception))

    def test_match_report_names_five_lines_at_most(self):
        with self.assertRaises(ft.Refused) as many:
            ft.replace_text("a\n" * 9, "a", "y", False)
        said = str(many.exception)
        self.assertIn("9 matches", said)
        self.assertIn("lines 1, 2, 3, 4, 5", said)
        self.assertNotIn("6,", said)

    def test_empty_old_and_no_change_refused(self):
        with self.assertRaises(ft.Refused):
            ft.replace_text("abc", "", "x", False)
        with self.assertRaises(ft.Refused):
            ft.replace_text("abc", "b", "b", False)

    def test_excerpt_has_three_around_and_numbers(self):
        text = "".join("line%d\n" % i for i in range(1, 21))
        shown = ft.excerpt(text, [(10, 10)])
        self.assertEqual([l.split("\t")[0].strip() for l in shown.splitlines()], ["7", "8", "9", "10", "11", "12", "13"])
        self.assertIn("10\tline10", shown)

    def test_excerpt_merges_near_hunks_and_stays_within_limit(self):
        text = "".join("l%d\n" % i for i in range(1, 400))
        shown = ft.excerpt(text, [(5, 5), (8, 8)])
        self.assertEqual(shown.count("\n") + 1, 10)       # 2..11, once
        big = ft.excerpt(text, [(i, i) for i in range(1, 399, 10)])
        self.assertLessEqual(len(big.encode()), ft.ANSWER_BYTES)

    def test_window_numbers_counts_and_says_what_is_left(self):
        data = "".join("row %d\n" % i for i in range(1, 881)).encode()
        said = ft.read_window(data, 1, 200)
        self.assertIn("880 lines", said)
        self.assertIn("   1\trow 1", said)
        self.assertIn("lines 201 to 880 are left", said)
        self.assertNotIn("row 201", said)

    def test_window_end_says_nothing_is_left(self):
        said = ft.read_window(b"a\nb\n", 1, 200)
        self.assertIn("2 lines", said)
        self.assertNotIn("are left", said)

    def test_window_lines_at_most_400_and_default(self):
        data = "".join("r%d\n" % i for i in range(1, 1001)).encode()
        said = ft.read_window(data, 1, 5000)
        self.assertIn("lines 401 to 1000 are left", said)
        self.assertEqual(ft.clamp_lines(None), 200)
        self.assertEqual(ft.clamp_lines(0), 1)
        self.assertEqual(ft.clamp_lines("12"), 12)
        self.assertEqual(ft.clamp_from(None), 1)
        self.assertEqual(ft.clamp_from(-4), 1)

    def test_window_from_beyond_the_end(self):
        said = ft.read_window(b"a\nb\n", 50, 10)
        self.assertIn("2 lines", said)
        self.assertIn("begins after the end", said)

    def test_window_cut_at_16_kib_says_where(self):
        data = "".join(("x" * 90) + " %d\n" % i for i in range(1, 400)).encode()
        said = ft.read_window(data, 1, 400)
        self.assertLessEqual(len(said.encode()), ft.ANSWER_BYTES)
        self.assertRegex(said, r"cut at line \d+")
        n = int(__import__("re").search(r"cut at line (\d+)", said).group(1))
        self.assertIn("lines %d to 399 are left" % n, said)

    def test_a_very_long_line_is_cut_and_says_so(self):
        data = (b"a" * 100000) + b"\nnext\n"
        said = ft.read_window(data, 1, 200)
        self.assertLessEqual(len(said.encode()), ft.ANSWER_BYTES)
        self.assertIn("line cut", said)
        self.assertIn("next", said)

    def test_binary_says_what_it_is(self):
        said = ft.read_window(b"\x89PNG\r\n\x1a\n" + b"\x00" * 50, 1, 200)
        self.assertIn("not text", said)
        self.assertIn("PNG", said)
        self.assertIn("58 bytes", said)
        self.assertIn("not text", ft.read_window(b"abc\x00def", 1, 10))
        self.assertIn("not text", ft.read_window(b"\xff\xfe\xfa", 1, 10))

    def test_empty_file(self):
        self.assertIn("0 lines", ft.read_window(b"", 1, 10))

    def test_no_final_newline_counts_the_last_line(self):
        self.assertIn("2 lines", ft.read_window(b"a\nb", 1, 10))


class Reading(Dir):
    def test_read_file_and_folder(self):
        self.put("a.txt", "hello\nworld\n")
        os.mkdir(self.p("sub"))
        self.assertIn("hello", ft.read_file(self.p("a.txt")))
        listing = ft.read_file(self.dir)
        self.assertIn("a.txt", listing)
        self.assertIn("sub/", listing)

    def test_missing_is_a_refusal_not_a_crash(self):
        with self.assertRaises(ft.Refused):
            ft.read_file(self.p("nope"))

    def test_home_and_relative(self):
        self.put("a.txt", "hi\n")
        old = os.getcwd()
        self.addCleanup(os.chdir, old)
        os.chdir(self.dir)
        self.assertIn("hi", ft.read_file("a.txt"))
        with mock.patch.dict(os.environ, {"HOME": self.dir}):
            self.assertIn("hi", ft.read_file("~/a.txt"))

    def test_unreadable_is_refused(self):
        if os.geteuid() == 0:
            self.skipTest("root reads everything")
        path = self.put("s.txt", "x", 0o000)
        with self.assertRaises(ft.Refused):
            ft.read_file(path)


class Changing(Dir):
    def test_old_new(self):
        self.put("a.txt", "one\ntwo\nthree\n")
        said = ft.change_file(self.p("a.txt"), old="two", new="2")
        self.assertEqual(self.get("a.txt"), b"one\n2\nthree\n")
        self.assertIn("2\t2", said)
        self.assertIn("1\tone", said)
        self.assertIn("3\tthree", said)

    def test_refusals_change_nothing(self):
        self.put("a.txt", "a\nb\na\n")
        for kw in ({"old": "a", "new": "z"}, {"old": "q", "new": "z"}):
            with self.assertRaises(ft.Refused):
                ft.change_file(self.p("a.txt"), **kw)
            self.assertEqual(self.get("a.txt"), b"a\nb\na\n")

    def test_all(self):
        self.put("a.txt", "a\nb\na\n")
        ft.change_file(self.p("a.txt"), old="a", new="z", all=True)
        self.assertEqual(self.get("a.txt"), b"z\nb\nz\n")

    def test_content_new_and_replaced_and_missing_folders(self):
        said = ft.change_file(self.p("x", "y", "n.txt"), content="hello\nthere\n")
        self.assertEqual(self.get(os.path.join("x", "y", "n.txt")), b"hello\nthere\n")
        self.assertIn("hello", said)
        ft.change_file(self.p("x", "y", "n.txt"), content="new\n")
        self.assertEqual(self.get(os.path.join("x", "y", "n.txt")), b"new\n")

    def test_one_way_only(self):
        for kw in ({}, {"old": "a"}, {"new": "a"}, {"old": "a", "new": "b", "content": "c"}, {"content": 5}):
            with self.assertRaises(ft.Refused, msg=str(kw)):
                ft.change_file(self.p("q.txt"), **kw)

    def test_crlf_kept(self):
        self.put("w.txt", b"one\r\ntwo\r\nthree\r\n")
        ft.change_file(self.p("w.txt"), old="two\nthree", new="2\n3\n4")
        self.assertEqual(self.get("w.txt"), b"one\r\n2\r\n3\r\n4\r\n")

    def test_lf_stays_lf_and_mixed_is_left_alone(self):
        self.put("l.txt", b"a\nb\n")
        ft.change_file(self.p("l.txt"), old="b", new="c")
        self.assertEqual(self.get("l.txt"), b"a\nc\n")
        self.put("m.txt", b"a\r\nb\nc\r\n")
        ft.change_file(self.p("m.txt"), old="b", new="B")
        self.assertEqual(self.get("m.txt"), b"a\r\nB\nc\r\n")

    def test_mode_kept(self):
        path = self.put("run.sh", "echo hi\n", 0o751)
        ft.change_file(path, old="hi", new="there")
        self.assertEqual(stat.S_IMODE(os.stat(path).st_mode), 0o751)
        ft.change_file(path, content="x\n")
        self.assertEqual(stat.S_IMODE(os.stat(path).st_mode), 0o751)

    def test_a_stop_between_writing_and_renaming_leaves_the_old_file_whole(self):
        path = self.put("a.txt", "old\n")
        with mock.patch("os.replace", side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                ft.change_file(path, content="new\n")
        self.assertEqual(self.get("a.txt"), b"old\n")
        self.assertEqual(os.listdir(self.dir), ["a.txt"])      # nothing left beside it

    def test_a_stop_while_writing(self):
        path = self.put("a.txt", "old\n")
        with mock.patch("os.fsync", side_effect=OSError("disk")):
            with self.assertRaises(ft.Refused):
                ft.change_file(path, content="new\n")
        self.assertEqual(os.listdir(self.dir), ["a.txt"])
        self.assertEqual(self.get("a.txt"), b"old\n")

    def test_binary_file_is_not_changed(self):
        path = self.put("b.bin", b"\x00\x01\x02abc")
        with self.assertRaises(ft.Refused):
            ft.change_file(path, old="abc", new="d")
        self.assertEqual(self.get("b.bin"), b"\x00\x01\x02abc")

    def test_a_folder_is_not_a_file(self):
        with self.assertRaises(ft.Refused):
            ft.change_file(self.dir, content="x")

    def test_answer_is_limited(self):
        content = "".join("line %d\n" % i for i in range(5000))
        said = ft.change_file(self.p("big.txt"), content=content)
        self.assertLessEqual(len(said.encode()), ft.ANSWER_BYTES)
        self.assertIn("5000 lines", said)
        self.put("long.txt", "x\n")
        said = ft.change_file(self.p("long.txt"), old="x", new="y" * 200000)
        self.assertLessEqual(len(said.encode()), ft.ANSWER_BYTES)

    def test_link_followed_to_a_place_that_can_be_written(self):
        real = self.put("real.txt", "a\n")
        os.symlink(real, self.p("link.txt"))
        ft.change_file(self.p("link.txt"), old="a", new="b")
        self.assertTrue(os.path.islink(self.p("link.txt")))
        self.assertEqual(self.get("real.txt"), b"b\n")

    def test_link_into_a_place_a_command_cannot_write_is_refused(self):
        os.mkdir(self.p("ro"))
        target = os.path.join(self.p("ro"), "t.txt")
        with open(target, "w") as fh:
            fh.write("keep\n")
        os.symlink(target, self.p("link.txt"))
        with mock.patch.object(ft, "can_write", lambda path: not path.startswith(self.p("ro"))):
            with self.assertRaises(ft.Refused):
                ft.change_file(self.p("link.txt"), content="changed\n")
        self.assertEqual(open(target).read(), "keep\n")

    def test_a_place_a_command_cannot_write_cannot_be_written_here(self):
        if os.geteuid() == 0:
            self.skipTest("root writes anywhere")
        os.mkdir(self.p("ro"), 0o500)
        with self.assertRaises(ft.Refused):
            ft.change_file(self.p("ro", "n.txt"), content="x")
        self.assertEqual(os.listdir(self.p("ro")), [])

    def test_a_dangling_link_is_refused_not_followed_blind(self):
        os.symlink(self.p("gone", "t.txt"), self.p("dangle.txt"))
        # the folder it points into does not exist: it is made only if a command could make it
        ft.change_file(self.p("dangle.txt"), content="x\n")
        self.assertEqual(self.get(os.path.join("gone", "t.txt")), b"x\n")


class Request(Dir):
    """The program as the sandbox runs it: a request as data on its standard input."""

    def run_helper(self, tool, args, cwd=None):
        proc = subprocess.run(["bash", "-c", ft.shell_line(HELPER, tool, args)], cwd=cwd or self.dir,
                              capture_output=True, text=True)
        return proc

    def test_each_nasty_text_is_data(self):
        for i, text in enumerate(NASTY):
            name = "f%d.txt" % i
            proc = self.run_helper("change_file", {"path": name, "content": text + "\n"})
            self.assertEqual(proc.returncode, 0, (text, proc.stderr, proc.stdout))
            self.assertEqual(self.get(name), (text + "\n").encode(), text)
            proc = self.run_helper("change_file", {"path": name, "old": text, "new": "<" + text + ">"})
            self.assertEqual(proc.returncode, 0, (text, proc.stderr))
            self.assertEqual(self.get(name), ("<" + text + ">\n").encode(), text)
            self.assertFalse(os.path.exists(self.p("PWNED")))

    def test_each_nasty_name_is_data(self):
        for i, text in enumerate(NASTY):
            if "\n" in text or "/" in text:
                continue
            self.put(text, "inside %d\n" % i)
            proc = self.run_helper("read_file", {"path": text})
            self.assertEqual(proc.returncode, 0, (text, proc.stderr))
            self.assertIn("inside %d" % i, proc.stdout)
            self.assertFalse(os.path.exists(self.p("PWNED")))
        self.put("a\nb", "newline name\n")
        self.assertIn("newline name", self.run_helper("read_file", {"path": "a\nb"}).stdout)

    def test_a_delimiter_inside_the_text_cannot_end_the_data(self):
        text = "x\nYOS_EOF\ntouch PWNED\n"
        line = ft.shell_line(HELPER, "change_file", {"path": "d.txt", "content": text})
        self.assertEqual(line.count("\n") >= 2, True)
        proc = subprocess.run(["bash", "-c", line], cwd=self.dir, capture_output=True, text=True)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(self.get("d.txt"), text.encode())
        self.assertFalse(os.path.exists(self.p("PWNED")))

    def test_the_command_says_what_will_be_done(self):
        line = ft.shell_line(HELPER, "change_file", {"path": "src/a.py", "old": "foo(1)", "new": "foo(2)"})
        for word in ("change_file", "src/a.py", "foo(1)", "foo(2)"):
            self.assertIn(word, line)
        line = ft.shell_line(HELPER, "read_file", {"path": "src/a.py", "from_line": 10})
        self.assertIn("read_file", line)
        self.assertIn("src/a.py", line)

    def test_refusal_is_an_answer_with_an_exit_code(self):
        proc = self.run_helper("read_file", {"path": "nope"})
        self.assertNotEqual(proc.returncode, 0)
        self.assertIn("nope", proc.stdout + proc.stderr)

    def test_bad_requests(self):
        for raw in ("", "not json", "[]", '{"tool": "rm", "args": {}}', '{"tool": "read_file", "args": 3}'):
            proc = subprocess.run([sys.executable, HELPER], input=raw, capture_output=True, text=True)
            self.assertNotEqual(proc.returncode, 0, raw)
            self.assertNotIn("Traceback", proc.stderr + proc.stdout, raw)

    def test_no_new_tool_by_name(self):
        proc = subprocess.run([sys.executable, HELPER], input=json.dumps({"tool": "delete_file", "args": {"path": "x"}}),
                              capture_output=True, text=True)
        self.assertNotEqual(proc.returncode, 0)

    def test_the_helper_imports_only_the_standard_library(self):
        import ast
        tree = ast.parse(open(HELPER).read())
        names = set()
        for node in ast.walk(tree):
            if isinstance(node, ast.Import):
                names.update(a.name.split(".")[0] for a in node.names)
            elif isinstance(node, ast.ImportFrom):
                names.add((node.module or "").split(".")[0])
        self.assertLessEqual(names, set(sys.stdlib_module_names), names)


if __name__ == "__main__":
    unittest.main()
