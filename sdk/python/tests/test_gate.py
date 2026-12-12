"""The gate as `yantrik_ipc_transport::gate` has it: reading the ceiling and the mode, the order
ceiling → grant → mode, a grant spent only past the ceiling (#154), and what rides beside `args`
(`grant`, `agent_token`) — including the token being stripped before a grant is spent."""

import contextlib
import io
import json
import os
import subprocess
import time
import unittest

import support
from yantrik_surface import (Action, Authority, GrantRefused, Mode, Surface, agent_token, decide,
                             gate, grant_refusal, mode_from, wire)

G = support.RUST_GATE


class TestReadingTheFiles(unittest.TestCase):
    def test_the_ceiling_is_read_the_way_ceiling_from_reads_it(self):
        support.quoted(self, G, 'if key.trim() != "tool_permission" {')
        cases = {
            "tool_permission: dangerous": "dangerous",
            "theme: dark\ntool_permission: standard\n": "standard",
            'tool_permission: "dangerous"': "dangerous",
            "tool_permission: 'safe'": "safe",
            "  tool_permission  :  sensitive  ": "sensitive",
            "tool_permission: godmode": "sensitive",
            "tool_permission: dangerous # comment": "sensitive",
            "tool_permission: standard\ntool_permission: dangerous": "standard",
            "": "sensitive",
            "no colon here": "sensitive",
            "tool_permission: standard\r\n": "standard",
        }
        for text, expected in cases.items():
            self.assertEqual(gate.ceiling_from(text), expected, text)

    def test_a_missing_or_unreadable_settings_file_is_the_default(self):
        with support.Machine() as machine:
            self.assertEqual(gate.configured_ceiling(), "sensitive")
            with open(machine.settings, "wb") as f:
                f.write(b"tool_permission: \xff\xfe dangerous")
            self.assertEqual(gate.configured_ceiling(), "sensitive")
            machine.set_ceiling("dangerous")
            self.assertEqual(gate.configured_ceiling(), "dangerous")

    def test_the_mode_is_read_the_way_mode_from_reads_it(self):
        now = 1_800_000_000
        self.assertEqual(mode_from('{"mode":"auto"}', now), ("auto", set(), set()))
        for text in ("", "{}", "mode: auto", '{"mode":"yolo"}', '{"mode":"BYPASS"}', "[]",
                     '{"mode": 3}'):
            self.assertEqual(mode_from(text, now).name, "ask", text)
        bypass = {"mode": "bypass_all", "previous": "auto", "bypass_expires_unix": now + 60}
        self.assertEqual(mode_from(json.dumps(bypass), now).name, "bypass_all")
        self.assertEqual(mode_from(json.dumps(bypass), now + 60).name, "auto")
        # The old plain `bypass` is Auto (#1687), in the file and as what a lapse falls back to.
        self.assertEqual(mode_from('{"mode":"bypass"}', now).name, "auto")
        self.assertEqual(mode_from(json.dumps(dict(bypass, previous="bypass")), now + 60).name, "auto")
        self.assertEqual(mode_from(json.dumps(dict(bypass, previous="bypass_all")), now + 60).name, "ask")
        self.assertEqual(mode_from(json.dumps(dict(bypass, previous=None)), now + 60).name, "ask")
        # Ending Bypass clears the session rules wherever it lands (#1687).
        ruled = dict(bypass, session_rules=[{"app": "terminal", "action": "run"}])
        self.assertEqual(len(mode_from(json.dumps(ruled), now).session_rules), 1)
        self.assertEqual(mode_from(json.dumps(ruled), now + 60), ("auto", set(), set()))
        self.assertEqual(mode_from(json.dumps(dict(ruled, previous="ask")), now + 60), ("ask", set(), set()))
        # `as_u64`: a deadline that is not a whole non-negative number is no deadline at all.
        for until in (None, -5, 1.5e9, "1800000000", True):
            self.assertEqual(
                mode_from(json.dumps(dict(bypass, bypass_expires_unix=until)), now).name,
                "bypass_all", until)
        rules = mode_from(json.dumps({"mode": "ask", "session_rules": [
            {"app": "notes", "action": "delete"}, {"app": "x"}, "junk", {"app": 1, "action": "y"},
        ]}), now)
        self.assertEqual(rules, Mode("ask", frozenset({("notes", "delete", "")})))
        self.assertTrue(rules.covers("notes", "delete"))
        self.assertFalse(rules.covers("notes", "open"))

    def test_the_mode_file_sits_beside_the_settings_file(self):
        with support.Machine():
            self.assertEqual(gate.mode_path().rsplit("/", 1)[0],
                             gate.settings_path().rsplit("/", 1)[0])
            self.assertTrue(gate.mode_path().endswith("mind-mode.json"))

    # #154, item 1: a shell that died in bypass left its last mode in the file, and nothing
    # rewrote it until the next shell start. The file names the shell that wrote it, and a
    # name that is not running reads as `ask`.
    @unittest.skipUnless(os.path.isdir("/proc"), "the liveness check reads /proc")
    def test_a_mode_file_that_names_a_dead_shell_reads_as_ask(self):
        # The dead pid is deterministic, not a guess at the process table: a child that has
        # been waited is gone from /proc, and if the kernel hands the pid out again, the
        # start time recorded here belongs to the child that was reaped, so the pair still
        # names nothing alive. Nothing sleeps and nothing races.
        boot = gate.boot_id()
        self.assertIsNotNone(boot, "this machine has booted")
        child = subprocess.Popen(["sleep", "30"])
        try:
            started = gate.proc_start_ticks(child.pid)
            self.assertIsNotNone(started, "a running child has a start time")
        finally:
            child.kill()
            child.wait()
        dead = {"mode": "bypass_all", "previous": "auto", "bypass_expires_unix": None,
                "shell_pid": child.pid, "shell_start_ticks": started, "boot_id": boot,
                "session_rules": [{"app": "calendar", "action": "delete_event"}]}
        read = mode_from(json.dumps(dead), 0)
        self.assertEqual(read.name, "ask", "a dead shell's bypass is not in force")
        self.assertEqual(read.session_rules, frozenset(), "its session rules died with it")

        # A live pid is not enough on its own: this process's own pid under a start time that
        # is not the kernel's — what a reused pid would look like — also reads as `ask`.
        live = gate.proc_start_ticks(os.getpid())
        self.assertIsNotNone(live, "this test is itself running")
        reused = {"mode": "auto", "shell_pid": os.getpid(), "shell_start_ticks": live + 1,
                  "boot_id": boot}
        self.assertEqual(mode_from(json.dumps(reused), 0).name, "ask")

        # A live shell's own identity is honoured, and half an identity fails closed.
        alive = {"mode": "auto", "shell_pid": os.getpid(), "shell_start_ticks": live,
                 "boot_id": boot}
        self.assertEqual(mode_from(json.dumps(alive), 0).name, "auto")
        half = {"mode": "auto", "shell_pid": os.getpid()}
        self.assertEqual(mode_from(json.dumps(half), 0).name, "ask")

        # A file that names no shell at all reads the way it always has.
        self.assertEqual(mode_from('{"mode":"auto"}', 0).name, "auto")

    # #333, item 1: the identity used to be the pid and start time alone, and the file
    # outlives a reboot on disk — in theory a new process could come up under the same pair
    # and resurrect the mode a dead shell left behind. The boot id in the file is the part no
    # reboot leaves standing: the kernel picks a fresh one every boot.
    @unittest.skipUnless(os.path.isfile("/proc/sys/kernel/random/boot_id"),
                         "the boot id check reads /proc")
    def test_an_identity_from_another_boot_reads_as_ask(self):
        boot = gate.boot_id()
        self.assertIsNotNone(boot)
        live = gate.proc_start_ticks(os.getpid())
        self.assertIsNotNone(live, "this test is itself running")

        # The whole identity, recorded in this boot, is honoured.
        alive = {"mode": "bypass_all", "shell_pid": os.getpid(), "shell_start_ticks": live,
                 "boot_id": boot}
        self.assertEqual(mode_from(json.dumps(alive), 0).name, "bypass_all")

        # The same pid under the same start time, recorded in a boot that has ended: what the
        # file left on disk across a reboot would look like if the kernel handed the pair out
        # again.
        stale = dict(alive, boot_id="00000000-0000-0000-0000-000000000000")
        self.assertEqual(mode_from(json.dumps(stale), 0).name, "ask")

        # A file from before the boot id existed names a live pid under a live start time and
        # nothing to tie the pair to this boot: two thirds of an identity fails closed like
        # half of one.
        pre_upgrade = {"mode": "bypass_all", "shell_pid": os.getpid(), "shell_start_ticks": live}
        self.assertEqual(mode_from(json.dumps(pre_upgrade), 0).name, "ask")

        # And a boot id on its own is no identity at all.
        lonely = {"mode": "bypass_all", "boot_id": boot}
        self.assertEqual(mode_from(json.dumps(lonely), 0).name, "ask")

    # #333, item 2: a child that exits and is NOT reaped keeps its pid and its start time in
    # /proc — as a zombie. An identity checked against the pair alone would call the shell
    # behind them alive; the state character says it is not.
    @unittest.skipUnless(os.path.isdir("/proc"), "the liveness check reads /proc")
    def test_a_shell_that_is_a_zombie_is_not_alive_either(self):
        boot = gate.boot_id()
        self.assertIsNotNone(boot, "this machine has booted")
        child = subprocess.Popen(["true"])
        started = None
        deadline = time.monotonic() + 10
        try:
            # Wait for the state the assertion needs — the child a zombie, unreaped — not for
            # a fixed time.
            while started is None and time.monotonic() < deadline:
                try:
                    with open("/proc/%d/stat" % child.pid, "rb") as f:
                        fields = f.read().decode("utf-8", "replace").rpartition(")")[2].split()
                    if fields and fields[0] == "Z":
                        started = int(fields[19])
                except (OSError, ValueError):
                    pass
                if started is None:
                    time.sleep(0.05)
            self.assertIsNotNone(started, "the child never reached the zombie state")
            doc = {"mode": "bypass_all", "shell_pid": child.pid, "shell_start_ticks": started,
                   "boot_id": boot}
            # Read while the zombie is still unreaped: the pid and start time are both in
            # /proc and both match the file, so only the state stands between this and
            # `bypass`.
            self.assertEqual(mode_from(json.dumps(doc), 0).name, "ask",
                             "a zombie's bypass died with it")
        finally:
            child.wait()

    def test_the_tables_are_the_rust_tables(self):
        support.quoted(self, G, 'pub const LADDER: [&str; 4] = ["safe", "standard", "sensitive", '
                                '"dangerous"];')
        support.quoted(self, G, 'pub const MODES: [(&str, &str); 4] = [\n    ("plan", "safe"),\n'
                                '    ("ask", "standard"),\n    ("auto", "sensitive"),\n'
                                '    ("bypass_all", "dangerous"),\n];')
        support.quoted(self, G, 'pub const TIME_BOXED: [&str; 1] = [BYPASS];')
        support.quoted(self, G, 'self.name != "bypass_all"')
        support.quoted(self, G, 'pub const SOCKET_FLOOR: &str = "standard";')
        support.quoted(self, G, 'pub const DEFAULT_MODE: &str = "ask";')
        support.quoted(self, G, 'pub const DEFAULT_CEILING: &str = "sensitive";')
        support.quoted(self, G, 'pub const MODE_FILE: &str = "mind-mode.json";')
        self.assertEqual(gate.LADDER, ("safe", "standard", "sensitive", "dangerous"))
        self.assertEqual(list(gate.MODES.items()), [("plan", "safe"), ("ask", "standard"),
                                                    ("auto", "sensitive"),
                                                    ("bypass_all", "dangerous")])
        self.assertEqual(gate.TIME_BOXED, ("bypass_all",))
        self.assertEqual((gate.SOCKET_FLOOR, gate.DEFAULT_MODE, gate.DEFAULT_CEILING,
                          gate.MODE_FILE), ("standard", "ask", "sensitive", "mind-mode.json"))


def at(ceiling, mode, granted=False):
    return Authority(ceiling, Mode(mode), granted)


class TestDecide(unittest.TestCase):
    def test_a_call_held_from_a_phone_asks_above_its_level_in_every_mode_but_full_bypass(self):
        # Full bypass asks nothing, "any approvals" included (#1357, round 4): the hold runs there.
        full = Authority("dangerous", Mode("bypass_all", frozenset()), asks_above=0)
        self.assertIsNone(decide(full, "notes", "new_note", "standard", "Make a note"))
        self.assertIsNone(decide(full, "calendar", "delete_event", "sensitive", DELETE))
        for mode in ("plan", "ask", "auto"):
            held = Authority("dangerous", Mode(mode, frozenset()), asks_above=0)
            self.assertIsNone(decide(held, "notes", "list_notes", "safe", "List them"), mode)
            err = decide(held, "notes", "new_note", "standard", "Make a note")
            self.assertTrue(err and err.startswith("GRANT:"), (mode, err))
            if mode != "plan":
                self.assertIn("request_approval", err, mode)
            held.granted = True
            self.assertIsNone(decide(held, "notes", "new_note", "standard", "Make a note"), mode)
        ruled = Authority("dangerous", Mode("auto", frozenset({("notes", "new_note", "")})), asks_above=0)
        self.assertIsNotNone(decide(ruled, "notes", "new_note", "standard", "Make a note"))

    def test_an_open_ended_action_asks_once_and_a_session_rule_covers_it(self):
        # Pranab's decision of 29 September 2026, as `gate.rs` holds it.
        support.quoted(self, G, "fn an_open_ended_action_asks_once_and_a_session_rule_covers_it()")
        support.quoted(self, "crates/yantrik-ipc-contracts/src/action_words.rs",
                       'pub const OPEN_ENDED: &str = "What it runs can do anything you can.";')
        self.assertEqual(gate.OPEN_ENDED, "What it runs can do anything you can.")
        run = "Type a command line into the active shell and press Return. " + gate.OPEN_ENDED
        for mode in ("ask", "auto"):
            for graded in ("standard", "sensitive"):
                err = decide(at("sensitive", mode), "terminal", "run", graded, run)
                self.assertTrue(err.startswith("GRANT: terminal.run is graded `%s`" % graded), err)
                self.assertIn("%s mode, which asks once before running anything like that" % mode, err)
                self.assertIn("Allowed for this session from the card", err)
                ruled = Authority("sensitive", Mode(mode, frozenset({("terminal", "run", "")})))
                self.assertIsNone(decide(ruled, "terminal", "run", graded, run), (mode, graded))
        self.assertIsNone(decide(at("sensitive", "ask"), "terminal", "read", "safe", run))
        # #1353: Bypass asks before nothing, a command included.
        self.assertIsNone(decide(at("sensitive", "bypass_all"), "terminal", "run", "sensitive", run))
        self.assertIn("plan mode, which raises no card for that",
                      decide(at("sensitive", "plan"), "terminal", "run", "standard", run))
        self.assertIsNone(decide(at("dangerous", "bypass_all"), "blender", "run_python", "dangerous", run))
        both = "Run a script, then delete what it made. It cannot be undone. " + gate.OPEN_ENDED
        ruled = Authority("dangerous", Mode("auto", frozenset({("terminal", "run_and_clean", "")})))
        err = decide(ruled, "terminal", "run_and_clean", "sensitive", both)
        self.assertIn(support.GATE_FINAL_WORD, err, "cannot-be-undone wins")
        self.assertNotIn("for this session", err)
        held = Authority("dangerous", Mode("auto", frozenset({("terminal", "run", "")})), asks_above=0)
        self.assertIn("person's phone", decide(held, "terminal", "run", "sensitive", run))

    def test_an_action_says_it_is_open_ended_the_way_the_rust_builder_does(self):
        support.quoted(self, support.RUST_CONTRACTS, "fn with_open_ended(description: &str) -> String {")
        a = Action("run", "Type a command line into the shell", "sensitive", open_ended=True)
        self.assertEqual(a.description,
                         "Type a command line into the shell. What it runs can do anything you can.")
        self.assertEqual(gate.with_open_ended(a.description), a.description, "said once")
        self.assertEqual(gate.with_open_ended("Run it.  "), "Run it. What it runs can do anything you can.")
        self.assertEqual(gate.with_open_ended(""), gate.OPEN_ENDED)
        self.assertEqual(a.schema()["description"], a.description)
        self.assertTrue(gate.open_ended(a.description.upper()))
        self.assertFalse(gate.open_ended("Type a command line into the shell"))
        s = Surface("terminal-under-test")

        @s.action(grade="sensitive", open_ended=True)
        def run(command: str) -> dict:
            """Type a command line into the active shell and press Return."""
            return {}
        described = {x["name"]: x for x in s.describe_json()["actions"]}
        self.assertTrue(described["run"]["description"].endswith(gate.OPEN_ENDED))

    def test_a_held_call_is_refused_for_the_hold_in_the_holds_words(self):
        # In plain bypass the hold is the only reason on a plain action, and the refusal must say
        # so (full bypass asks nothing, so there is no hold there to refuse for).
        fragment = "which asks before anything above `{above}` whatever the mode"
        support.quoted(self, G, fragment)
        held = Authority("dangerous", Mode("bypass", frozenset()), asks_above=0)
        err = decide(held, "notes", "new_note", "standard", "Make a note")
        self.assertEqual(err, (
            "GRANT: notes.new_note is graded `standard` and this call answers a turn from "
            "the person's phone, which asks before anything above `safe` whatever the mode — so it "
            "was not run. " + support.GATE_HOW))
        planned = Authority("dangerous", Mode("plan", frozenset()), asks_above=0)
        err = decide(planned, "notes", "new_note", "standard", "Make a note")
        self.assertIn("plan mode", err)
        self.assertNotIn("phone", err)

    """`gate.rs`'s own tests, ported one for one."""

    def test_the_order_is_ceiling_then_mode_and_each_says_which_it_was(self):
        err = decide(at("sensitive", "bypass_all"), "system-monitor", "kill_process", "dangerous")
        self.assertTrue(err.startswith("CEILING:") and "above this machine's `sensitive`" in err)
        err = decide(at("dangerous", "ask"), "system-monitor", "kill_process", "dangerous")
        self.assertTrue(err.startswith("GRANT:") and "ask mode" in err)
        self.assertIsNone(decide(at("dangerous", "bypass_all"), "system-monitor", "kill_process",
                                 "dangerous"))
        self.assertIsNone(decide(at("dangerous", "bypass_all"), "system-monitor", "kill_process",
                                 "dangerous"))
        self.assertTrue(decide(at("sensitive", "bypass_all"), "system-monitor", "kill_process",
                               "dangerous").startswith("CEILING:"))
        self.assertIsNone(decide(at("dangerous", "ask", granted=True), "system-monitor",
                                 "kill_process", "dangerous"))

    def test_standard_is_the_floor_in_every_mode_and_the_ceiling_still_binds_it(self):
        for mode in ("plan", "ask", "auto", "bypass_all"):
            self.assertIsNone(decide(at("sensitive", mode), "notifications", "notify",
                                     "standard"), mode)
        self.assertTrue(decide(at("safe", "bypass_all"), "notifications", "notify",
                               "standard").startswith("CEILING:"))

    def test_a_grade_off_the_ladder_is_refused_whatever_the_ceiling(self):
        err = decide(at("dangerous", "bypass_all"), "weather", "set_location", "catastrophic")
        self.assertTrue(err.startswith("CEILING:") and "not a level this OS defines" in err)

    def test_an_unknown_ceiling_is_the_default_not_an_opening(self):
        err = decide(at("everything", "bypass_all"), "a", "b", "dangerous")
        self.assertTrue(err.startswith("CEILING:"), err)

    def test_a_session_rule_covers_its_own_action_and_no_other(self):
        rules = Authority("dangerous", Mode("ask", frozenset({("notes", "delete", "")})))
        self.assertIsNone(decide(rules, "notes", "delete", "sensitive"))
        self.assertTrue(decide(rules, "notes", "purge", "sensitive").startswith("GRANT:"))

    def test_plan_says_no_card_is_coming(self):
        fragment = ('"GRANT: {app}.{action} is graded `{graded}` and this machine is in plan '
                    'mode, which raises no card for anything above `{SOCKET_FLOOR}` — so it was '
                    'not run. {PLAN}"')
        support.quoted(self, G, fragment)
        support.quoted(self, G, 'const PLAN: &str = "%s";' % support.GATE_PLAN)
        self.assertEqual(grant_refusal("notes", "delete", "sensitive", "plan"), support.render(
            fragment.strip('"'), app="notes", action="delete", graded="sensitive",
            SOCKET_FLOOR="standard", PLAN=support.GATE_PLAN))
        self.assertEqual(decide(at("dangerous", "plan"), "notes", "delete", "sensitive"),
                         grant_refusal("notes", "delete", "sensitive", Mode("plan")))

    def test_auto_names_what_it_runs_unasked(self):
        self.assertIn("in auto mode, which runs nothing above `sensitive`",
                      decide(at("dangerous", "auto"), "a", "b", "dangerous"))


DELETE = "Take an event off the calendar. It is not recoverable"
UPDATE = "Change an event's title, time or notes"


class TestWhatCannotBeUndone(unittest.TestCase):
    """`gate.rs`'s tests of the action's own description, ported: the dispatch reads the
    published purpose, so `yos act` or a raw socket is asked about `calendar.delete_event` in auto
    exactly as the shell's card and the bridge ask about it."""

    def test_what_its_own_description_says_cannot_be_undone_is_asked_about_on_every_door(self):
        self.assertIsNone(decide(at("sensitive", "auto"), "calendar", "update_event", "sensitive",
                                 UPDATE))
        fragment = ('"GRANT: {app}.{action} is graded `{graded}` and {final_word}, and this machine '
                    'is in {mode} mode, which asks before anything that cannot be undone — so it '
                    'was not run. {HOW}"')
        support.quoted(self, G, fragment)
        self.assertEqual(
            decide(at("sensitive", "auto"), "calendar", "delete_event", "sensitive", DELETE),
            "GRANT: calendar.delete_event is graded `sensitive` and its own description says it "
            "cannot be undone, and this machine is in auto mode, which asks before anything that "
            "cannot be undone — so it was not run. Ask the shell for approval first "
            "(`request_approval` with this app, action and these exact arguments, poll "
            "`approval_status`, then send the granted request_id as `grant` on app.act — `yos act` "
            "does all of that for you), or have the person at the machine press Allow when the "
            "card appears.")
        # Below the floor's grade too: a `standard` action that says so is asked about in ask.
        err = decide(at("sensitive", "ask"), "blender", "delete_object", "standard",
                     "Delete an object. Past that undo it is not recoverable.")
        self.assertTrue(err.startswith("GRANT:") and "cannot be undone" in err, err)
        # Bypass asks nobody, a grant answers it, and a `safe` read is never turned into a
        # card. Auto asks (the next test).
        self.assertIsNone(decide(at("sensitive", "bypass_all"), "calendar", "delete_event",
                                 "sensitive", DELETE))
        self.assertIsNotNone(decide(at("sensitive", "auto"), "calendar", "delete_event",
                                    "sensitive", DELETE))
        self.assertIsNone(decide(at("sensitive", "auto", granted=True), "calendar",
                                 "delete_event", "sensitive", DELETE))
        self.assertIsNone(decide(at("sensitive", "plan"), "files", "describe_trash", "safe",
                                 "Lists what was deleted permanently"))

    def test_auto_asks_before_what_cannot_be_undone_and_bypass_asks_nothing(self):
        support.quoted(self, G, "fn auto_asks_before_what_cannot_be_undone_and_bypass_asks_nothing()")
        commit = "Press the button that completes the purchase. It cannot be undone"
        err = decide(at("dangerous", "auto"), "calendar", "delete_event", "sensitive", DELETE)
        self.assertTrue(err.startswith("GRANT:"), err)
        self.assertIn("request_approval", err)
        self.assertIsNotNone(decide(at("dangerous", "auto"), "browser", "commit", "sensitive", commit))
        self.assertIsNone(decide(at("dangerous", "bypass_all"), "system-monitor", "kill_process",
                                 "dangerous"))
        for app, action, purpose in (("calendar", "delete_event", DELETE),
                                     ("browser", "commit", commit)):
            full = decide(at("dangerous", "bypass_all"), app, action, "sensitive", purpose)
            self.assertIsNone(full, "%s: Bypass asks nothing (decision D, #1687)" % action)
            self.assertIsNone(decide(at("dangerous", "auto", granted=True), app, action,
                                     "sensitive", purpose), action)
        ruled = Authority("dangerous", Mode("auto", frozenset({("calendar", "delete_event", "")})))
        self.assertIsNotNone(decide(ruled, "calendar", "delete_event", "sensitive", DELETE))
        self.assertTrue(Mode("auto").asks_before_what_cannot_be_undone())
        self.assertFalse(Mode("bypass_all").asks_before_what_cannot_be_undone())
        self.assertTrue(Mode("yolo").asks_before_what_cannot_be_undone())

    def test_a_session_rule_covers_the_agent_it_was_given_to_and_no_other(self):
        support.quoted(self, G, "fn a_session_rule_covers_the_agent_it_was_given_to_and_no_other()")
        run = "Run a command line in its own terminal. " + gate.OPEN_ENDED
        rules = frozenset({("terminal", "run", "hermes:main")})

        def as_agent(agent, rules):
            a = Authority("dangerous", Mode("ask", rules))
            a.held_by({"agent": agent} if agent else None)
            return a

        self.assertIsNone(decide(as_agent("hermes:main", rules), "terminal", "run", "sensitive", run))
        self.assertIsNotNone(decide(as_agent("pi:c-1", rules), "terminal", "run", "sensitive", run))
        self.assertIsNotNone(decide(as_agent("", rules), "terminal", "run", "sensitive", run))
        none_rule = frozenset({("terminal", "run", "")})
        self.assertIsNone(decide(as_agent("", none_rule), "terminal", "run", "sensitive", run))
        self.assertIsNotNone(decide(as_agent("hermes:main", none_rule), "terminal", "run", "sensitive", run))
        read = mode_from('{"mode":"ask","session_rules":[{"app":"terminal","action":"run",'
                         '"agent":"hermes:main"},{"app":"terminal","action":"run"}]}', 0)
        self.assertEqual(read.session_rules, {("terminal", "run", "hermes:main"), ("terminal", "run", "")})

    def test_a_session_rule_never_covers_what_cannot_be_undone_nor_anything_in_plan(self):
        def with_rule(mode, action):
            return Authority("dangerous", Mode(mode, frozenset({("calendar", action, "")})))

        self.assertIsNone(decide(with_rule("ask", "update_event"), "calendar", "update_event",
                                 "sensitive", "Move it"))
        err = decide(with_rule("ask", "delete_event"), "calendar", "delete_event", "sensitive",
                     DELETE)
        self.assertIn("cannot be undone", err)
        err = decide(with_rule("plan", "update_event"), "calendar", "update_event", "sensitive",
                     "Move it")
        self.assertTrue(err.startswith("GRANT:") and "plan mode" in err, err)

    def test_a_standing_rule_answers_only_in_auto_or_a_bypass_and_never_more(self):
        # `gate::tests::a_standing_rule_answers_only_where_a_session_rule_could_and_only_in_auto_or_a_bypass`.
        run = "Run a command line in its own terminal. What it runs can do anything you can."
        standing = frozenset({("shell", "agent_run"), ("calendar", "delete_event")})

        def with_standing(ceiling, mode, asks_above=None):
            return Authority(ceiling, Mode(mode, frozenset(), standing), asks_above=asks_above)

        for mode in ("plan", "ask", "auto", "bypass_all"):
            ruled = with_standing("dangerous", mode)
            self.assertEqual(decide(ruled, "shell", "agent_run", "sensitive", run) is None,
                             mode in ("auto", "bypass_all"), mode)
            self.assertEqual(decide(ruled, "shell", "agent_run", "dangerous", run) is None,
                             mode == "bypass_all", mode)
            self.assertEqual(decide(ruled, "calendar", "delete_event", "sensitive", DELETE) is None,
                             mode == "bypass_all", mode)
            self.assertTrue(decide(with_standing("standard", mode), "shell", "agent_run",
                                   "sensitive", run).startswith("CEILING:"), mode)
            self.assertEqual(decide(with_standing("dangerous", mode, asks_above=0), "shell",
                                    "agent_run", "sensitive", run) is None, mode == "bypass_all", mode)
        # Read from the file under their own key, and still read after a bypass lapses back to
        # auto — where they answer — or ask, where they do not.
        now = 1_800_000_000
        doc = {"mode": "bypass_all", "previous": "auto", "bypass_expires_unix": now,
               "session_rules": [{"app": "files", "action": "move"}],
               "standing_rules": [{"app": "shell", "action": "agent_run"}, {"app": 1}]}
        read = mode_from(json.dumps(doc), now - 1)
        self.assertEqual(read.standing_rules, {("shell", "agent_run")})
        lapsed = mode_from(json.dumps(doc), now)
        # Ending Bypass clears the session rules wherever it lands (#1687).
        self.assertEqual((lapsed.name, lapsed.session_rules), ("auto", set()))
        for back in ("ask", "plan"):
            down = mode_from(json.dumps(dict(doc, previous=back)), now)
            self.assertEqual((down.name, down.session_rules), (back, set()))
        self.assertTrue(lapsed.standing_covers("shell", "agent_run", 2))
        lapsed = mode_from(json.dumps(dict(doc, previous="ask")), now)
        self.assertFalse(lapsed.standing_covers("shell", "agent_run", 2))

    def test_plan_says_so_when_the_reason_is_the_description(self):
        fragment = ('"GRANT: {app}.{action} is graded `{graded}` and {final_word}, and this machine '
                    'is in plan mode, which raises no card for that — so it was not run. {PLAN}"')
        support.quoted(self, G, fragment)
        self.assertEqual(
            decide(at("dangerous", "plan"), "calendar", "delete_event", "sensitive", DELETE),
            "GRANT: calendar.delete_event is graded `sensitive` and its own description says it "
            "cannot be undone, and this machine is in plan mode, which raises no card for that — "
            "so it was not run. Say what you would do and let the person decide; they switch the "
            "mode from the chip in the status bar.")

    def test_the_phrases_are_read_the_way_the_gate_reads_them(self):
        support.quoted(self, G, 'pub const UNRECOVERABLE_PHRASES: [&str; 7] = [')
        self.assertTrue(gate.unrecoverable(DELETE))
        self.assertTrue(gate.unrecoverable("THIS CANNOT BE UNDONE"))
        self.assertTrue(gate.unrecoverable("there is no undo to argue with"))
        self.assertFalse(gate.unrecoverable("Move a file or folder to recoverable Trash"))
        self.assertFalse(gate.unrecoverable(""))
        self.assertEqual(len(gate.UNRECOVERABLE_PHRASES), 7)

    def test_a_cap_is_compared_on_this_ladder(self):
        self.assertIs(gate.permits("standard", "safe"), True)
        self.assertIs(gate.permits("standard", "dangerous"), False)
        self.assertIs(gate.permits("nonsense", "sensitive"), True)
        self.assertIs(gate.permits("nonsense", "dangerous"), False)
        self.assertIsNone(gate.permits("dangerous", "spicy"))

    def test_the_dispatch_reads_the_published_description(self):
        with support.Machine("dangerous", "auto"):
            s = Surface("calendar")

            @s.action("delete_event", grade="sensitive", description=DELETE)
            def delete_event(id: str) -> dict:
                return {"deleted": id}

            @s.action("update_event", grade="sensitive", description=UPDATE)
            def update_event(id: str) -> dict:
                return {"updated": id}

            self.assertTrue(s.act({"action": "update_event", "args": {"id": "1"}})["accepted"])
            with self.assertRaises(wire.RpcError) as caught:
                s.act({"action": "delete_event", "args": {"id": "1"}})
            self.assertIn("its own description says it cannot be undone", caught.exception.message)


class Shell:
    """A stand-in for the shell's store: `ok-*` ids hold once, for exactly
    `system-monitor.kill_process {"pid": 42}` — the stand-in `gate.rs`'s tests use."""

    def __init__(self):
        self.spent = []
        self.calls = []
        self.callers = []

    def __call__(self, grant, app, action, args, caller=None):
        self.calls.append((grant, app, action, args))
        self.callers.append(caller)
        if not grant.startswith("ok-"):
            raise GrantRefused("no approval request `%s`." % grant)
        if (app, action, args) != ("system-monitor", "kill_process", {"pid": 42}):
            raise GrantRefused("`%s` was approved for another call, and this call carries %s."
                               % (grant, json.dumps(args)))
        if grant in self.spent:
            raise GrantRefused("`%s` was already used." % grant)
        self.spent.append(grant)


def no_reach(token, what):
    """The shell's answer to `reach_of` for a live token with no role: nothing to hold it to."""
    return {"jsonrpc": "2.0", "id": 1, "result": {"accepted": True, "settled": True,
                                                  "result": {"reach": None, "known": True}}}


def sysmon(shell):
    s = Surface("system-monitor", spend_grant=shell, ask_shell=no_reach)
    seen = {}

    @s.action("kill_process", grade="dangerous")
    def kill_process(pid: int) -> dict:
        """End a process. It is not recoverable."""
        seen["token"] = agent_token()
        return {"killed": pid}

    return s, seen


class TestGrants(support.MachineCase):
    ceiling = "dangerous"
    mode = "ask"

    def test_a_grant_is_not_spent_on_an_act_the_ceiling_refuses(self):
        shell = Shell()
        self.machine.set_ceiling("sensitive")
        s, _ = sysmon(shell)
        call = {"action": "kill_process", "args": {"pid": 42}, "grant": "ok-154"}
        self.assertTrue(self.refusal(lambda: s.act(call)).startswith("CEILING:"))
        self.assertEqual(shell.calls, [], "the ceiling's refusal, before anything is spent")
        self.machine.set_ceiling("dangerous")
        self.assertTrue(s.act(call)["accepted"], "left unspent by the refusal, so it holds now")
        message = self.refusal(lambda: s.act(call))
        self.assertTrue(message.startswith("GRANT:") and "already used" in message, message)

    def test_a_grant_is_not_spent_on_a_call_its_own_arguments_refuse(self):
        shell = Shell()
        s, _ = sysmon(shell)
        for args, refusal in (
                ({"pid": "forty-two"},
                 "`kill_process` argument `pid` must be an integer, and a string arrived"),
                ({}, "`kill_process` needs argument `pid`"),
                ({"pid": 42, "signal": 9}, "`kill_process` has no argument `signal`; it takes: pid")):
            self.assertEqual(self.refusal(lambda a=args: s.act({"action": "kill_process",
                                                                "args": a, "grant": "ok-1"})),
                             refusal)
        self.assertEqual(shell.calls, [], "the arguments were answered before anything was spent")
        self.assertTrue(s.act({"action": "kill_process", "args": {"pid": 42},
                               "grant": "ok-1"})["accepted"], "the same grant, the call right")
        self.assertEqual(shell.spent, ["ok-1"])

    def test_a_grant_is_bound_to_the_arguments_as_sent(self):
        shell = Shell()
        s, _ = sysmon(shell)
        message = self.refusal(lambda: s.act({"action": "kill_process", "args": {"pid": "42"},
                                              "grant": "ok-2"}))
        self.assertIn("approved for another call", message, "\"42\" on the call is not 42 on the card")

    def test_a_grant_that_does_not_hold_ends_the_call_in_the_shells_words(self):
        fragment = ('"GRANT: `{id}` does not authorise {app_id}.{action} — {why} Nothing was run; '
                    'a grant covers one action, once, with the arguments the person was shown."')
        support.quoted(self, G, fragment)
        s, _ = sysmon(Shell())
        message = self.refusal(lambda: s.act({"action": "kill_process", "args": {"pid": 42},
                                              "grant": "made-up"}))
        self.assertEqual(message, support.render(
            fragment.strip('"'), id="made-up", app_id="system-monitor", action="kill_process",
            why="no approval request `made-up`."))

    def test_any_grant_attached_is_spent_even_where_the_mode_would_not_ask(self):
        self.machine.set_mode("bypass_all")
        shell = Shell()
        s, _ = sysmon(shell)
        message = self.refusal(lambda: s.act({"action": "kill_process", "args": {"pid": 7},
                                              "grant": "ok-1"}))
        self.assertIn("approved for another call", message)

    def test_a_grant_rides_as_text_and_an_empty_one_is_none(self):
        self.assertEqual(gate.grant_of({"grant": " appr-7 "}), "appr-7")
        self.assertIsNone(gate.grant_of({"grant": ""}))
        self.assertIsNone(gate.grant_of({"grant": 7}))
        self.assertIsNone(gate.grant_of({}))
        s, _ = sysmon(Shell())
        # An empty grant is no grant: the mode refuses as if none came.
        self.assertTrue(self.refusal(lambda: s.act({"action": "kill_process", "args": {"pid": 42},
                                                    "grant": "  "})).startswith("GRANT: system"))

    def test_an_unknown_action_is_answered_before_a_grant_is_looked_at(self):
        shell = Shell()
        s, _ = sysmon(shell)
        self.assertTrue(self.refusal(lambda: s.act({"action": "nope", "grant": "ok-2"}))
                        .startswith("unknown action `nope`"))
        self.assertEqual(shell.calls, [])

    def test_the_grant_is_spent_against_the_arguments_without_the_agent_token(self):
        shell = Shell()
        s, seen = sysmon(shell)
        with contextlib.redirect_stderr(io.StringIO()) as said:
            out = s.act({"action": "kill_process",
                         "args": {"pid": 42, "agent_token": "smuggled"},
                         "agent_token": " tok-1 ", "grant": "ok-token"})
        self.assertIn("an agent token arrived inside `args`; it was removed and not used",
                      said.getvalue())
        self.assertNotIn("smuggled", said.getvalue(), "the token itself is never logged")
        self.assertTrue(out["accepted"])
        self.assertEqual(shell.calls, [("ok-token", "system-monitor", "kill_process",
                                        {"pid": 42})])
        self.assertEqual(seen["token"], "tok-1", "the token beside args reaches the handler")
        self.assertIsNone(agent_token(), "and is gone once the dispatch is over")
        # Spent as no agent: the shell cannot yet believe an agent forwarded by a Python app (#466).
        self.assertEqual(shell.callers, [None])

    def test_a_token_inside_args_alone_is_removed_and_not_used(self):
        self.machine.set_mode("bypass_all")
        s, seen = sysmon(Shell())
        with contextlib.redirect_stderr(io.StringIO()):
            s.act({"action": "kill_process", "args": {"pid": 1, "agent_token": "smuggled"}})
        self.assertIsNone(seen["token"])
        support.quoted(self, G, 'pub const AGENT_TOKEN: &str = "agent_token";')

    def test_a_parameter_cannot_be_called_agent_token(self):
        with self.assertRaises(ValueError):
            gate_surface = Surface("x")

            @gate_surface.action("a")
            def a(agent_token: str) -> dict:
                """Try."""
                return {}


if __name__ == "__main__":
    unittest.main()
