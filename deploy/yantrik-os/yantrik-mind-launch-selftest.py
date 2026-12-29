#!/usr/bin/env python3
"""Selftest for yantrik-mind-launch: how it reads the Mind's settings, the two names it gives
the Mind when the settings leave them out, and the two keys only the unit may set. Run: python3 deploy/yantrik-os/yantrik-mind-launch-selftest.py"""
import importlib.machinery
import importlib.util
import json
import os
import re
import signal
import sqlite3
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
_loader = importlib.machinery.SourceFileLoader("mind_launch", os.path.join(HERE, "yantrik-mind-launch"))
_spec = importlib.util.spec_from_loader("mind_launch", _loader)
launch = importlib.util.module_from_spec(_spec)
_loader.exec_module(launch)

SYSTEM = (
    "root:x:0:0:root:/root:/bin/bash\n"
    "yantrik-mind:x:999:999:Yantrik Mind:/var/lib/yantrik-mind:/usr/sbin/nologin\n"
    "nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin\n"
)


class Passwd:
    def __init__(self, text):
        self.text = text

    def __enter__(self):
        fd, self.path = tempfile.mkstemp()
        with os.fdopen(fd, "w") as f:
            f.write(self.text)
        return self.path

    def __exit__(self, *_):
        os.unlink(self.path)


class PersonName(unittest.TestCase):
    def name(self, extra):
        with Passwd(SYSTEM + extra) as p:
            return launch.person_name(p)

    def test_the_one_person_is_named_by_their_full_name(self):
        self.assertEqual(self.name("yantrik:x:1000:1000:Yantrik Live,,,:/home/yantrik:/bin/bash\n"), "Yantrik Live")

    def test_a_person_without_a_full_name_is_their_login(self):
        self.assertEqual(self.name("asha:x:1000:1000::/home/asha:/bin/bash\n"), "asha")

    def test_no_person_or_several_is_no_guess(self):
        self.assertIsNone(self.name(""))
        self.assertIsNone(self.name(
            "asha:x:1000:1000:Asha:/home/asha:/bin/bash\nravi:x:1001:1001:Ravi:/home/ravi:/bin/bash\n"))

    def test_a_locked_out_account_in_the_person_range_is_not_a_person(self):
        self.assertEqual(self.name(
            "asha:x:1000:1000:Asha:/home/asha:/bin/bash\nsvc:x:1001:1001:Svc:/:/usr/sbin/nologin\n"), "Asha")

    def test_control_characters_never_reach_the_persona(self):
        self.assertEqual(self.name("a:x:1000:1000:Asha\x1b[2J\x07 Rao:/home/a:/bin/bash\n"), "Asha[2J Rao")

    def test_an_unreadable_file_is_no_name(self):
        self.assertIsNone(launch.person_name("/nonexistent/passwd"))


class FillDefaults(unittest.TestCase):
    PERSON = "yantrik:x:1000:1000:Yantrik Live:/home/yantrik:/bin/bash\n"

    def filled(self, env, passwd=PERSON):
        with Passwd(SYSTEM + passwd) as p:
            launch.fill_defaults(env, p)
        return env

    def test_the_mind_is_given_the_pickers_name_and_its_persons(self):
        env = self.filled({})
        self.assertEqual(env["YM_MIND_NAME"], "Yantrik Mind")
        self.assertEqual(env["YM_OPERATOR"], "Yantrik Live")

    def test_the_settings_always_win(self):
        env = self.filled({"YM_MIND_NAME": "Friday", "YM_OPERATOR": ""})
        self.assertEqual(env, {"YM_MIND_NAME": "Friday", "YM_OPERATOR": ""})

    def test_with_no_one_person_the_operator_is_left_unset(self):
        env = self.filled({}, passwd="")
        self.assertNotIn("YM_OPERATOR", env)
        self.assertEqual(env["YM_MIND_NAME"], "Yantrik Mind")


class ApplySettings(unittest.TestCase):
    UNIT = {"YANTRIK_PERSON_UID": "1000", "YM_MEMORY_SOCKET": "/run/yantrik-mind/1000/memory.sock", "YM_DB": "/var/lib/yantrik-mind/mind.db"}

    def test_the_units_memory_socket_and_person_reach_the_mind(self):
        env = dict(self.UNIT)
        launch.apply_settings(env, {"YM_PRIMARY_BRAIN": "gateway"})
        self.assertEqual(env, dict(self.UNIT, YM_PRIMARY_BRAIN="gateway"))

    def test_the_settings_file_cannot_change_the_socket_or_its_person(self):
        env = dict(self.UNIT)
        launch.apply_settings(env, {"YANTRIK_PERSON_UID": "0", "YM_MEMORY_SOCKET": "/tmp/x.sock", "YM_DB": ":memory:"})
        self.assertEqual(env, self.UNIT)

    def test_without_the_drop_in_the_settings_file_cannot_supply_them(self):
        env = {}
        launch.apply_settings(env, {"YANTRIK_PERSON_UID": "1001", "YM_MEMORY_SOCKET": "/run/yantrik-mind/1001/memory.sock"})
        self.assertEqual(env, {})


class Parse(unittest.TestCase):
    def test_settings_are_read_as_systemd_reads_an_environment_file(self):
        self.assertEqual(
            launch.parse("# c\n\nexport A=1\nB='x y'\nC=\"q \\\"z\\\"\"\nbad line\n1X=no\n"),
            {"A": "1", "B": "x y", "C": 'q "z"'},
        )


class AbstractSockets(unittest.TestCase):
    def test_a_kernel_without_the_scope_warns_and_the_mind_still_starts(self):
        import io
        from contextlib import redirect_stderr
        import yantrik_landlock

        def refuse():
            raise yantrik_landlock.Unavailable(0, "Landlock ABI 0")

        real, yantrik_landlock.scope_abstract_unix = yantrik_landlock.scope_abstract_unix, refuse
        try:
            err = io.StringIO()
            with redirect_stderr(err):
                launch.close_abstract_sockets()
        finally:
            yantrik_landlock.scope_abstract_unix = real
        self.assertIn("abstract sockets stay open", err.getvalue())


class Front(unittest.TestCase):
    # What the hand-over writes (#673), and the unit's own environment.
    HANDED = {"YM_PRIMARY_BRAIN": "yantrik-gateway:picked", "YM_GATEWAY_URL": "http://127.0.0.1:7460/v1", "YM_GATEWAY_KEY": "k",
              "YM_MEMORY_SERVER": "127.0.0.1:7440", "YM_WEB": "off", "HTTPS_PROXY": "http://127.0.0.1:7450"}

    def choice(self, env):
        import io
        from contextlib import redirect_stderr
        err = io.StringIO()
        with redirect_stderr(err):
            return launch.front_choice(env), err.getvalue()

    def test_the_front_answers_unless_the_engine_is_asked_for(self):
        for env in ({}, {"YANTRIK_MIND_FRONT": ""}, {"YANTRIK_MIND_FRONT": " Plain "}, self.HANDED):
            self.assertEqual(self.choice(env), ("plain", ""), env)
        self.assertEqual(self.choice({"YANTRIK_MIND_FRONT": "engine"}), ("engine", ""))

    def test_a_mind_set_up_for_what_the_front_does_not_do_stays_as_it_is(self):
        for line in ({"YM_TELEGRAM_TOKEN": "s3cret"}, {"YM_HA_URL": "http://s3cret"}, {"YM_IMMICH_URL": "http://s3cret"},
                     {"YM_EMAIL": "s3cret@example.org"}, {"YM_GITHUB_TOKEN": "s3cret"}):
            chosen, said = self.choice({**self.HANDED, **line})
            self.assertEqual(chosen, "engine", line)
            self.assertNotIn("s3cret", said)
            self.assertEqual(len(said.splitlines()), 1)
            self.assertEqual(self.choice({**self.HANDED, **line, "YANTRIK_MIND_FRONT": "plain"}), ("plain", ""), "the person's word wins")
            self.assertEqual(self.choice({**self.HANDED, **dict.fromkeys(line, " ")})[0], "plain", "an empty line sets nothing up")

    def test_a_mind_with_a_model_of_its_own_keeps_it(self):
        for env in ({"YM_PRIMARY_BRAIN": "ollama-cloud:kimi-k3"}, {"ANTHROPIC_API_KEY": "s3cret"}, {"OLLAMA_CLOUD_KEY": "s3cret"},
                    {"YM_LOCAL_OLLAMA_URL": "http://box:11434"}, {"NANOGPT_KEY": "s3cret"}, {"OPEN_ROUTER_KEY": "s3cret"},
                    {"YM_BRAIN_POOL": "a,b"}, {"YM_ROLE_CHAT": "x:y"}):
            chosen, said = self.choice(env)
            self.assertEqual(chosen, "engine", env)
            self.assertNotIn("s3cret", said)
        # An old key left in the file, and the desktop's account picked since: the front has its model.
        self.assertEqual(self.choice({**self.HANDED, "ANTHROPIC_API_KEY": "k"}), ("plain", ""))

    def test_a_mind_with_tools_of_its_own_keeps_them(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "mcp.json")
            env = {**self.HANDED, "YM_MCP_CONFIG": path}
            self.assertEqual(self.choice(env)[0], "plain", "no such file")
            for text, chosen in (('{"mcpServers": {"yantrik-os": {"command": "/opt/yantrik/bin/yos-mcp"}}}', "plain"),
                                 ('{"mcpServers": {}}', "plain"),
                                 ('{"mcpServers": {"yantrik-os": {"command": "/opt/yantrik/bin/yos-mcp"}, "weather": {}}}', "engine"),
                                 ('{"mcpServers": {"yantrik-os": {"command": "/opt/yantrik/live/yos-mcp"}}}', "engine"),
                                 ('{"mcpServers": {"yantrik-os": {"command": "/opt/yantrik/bin/yos-mcp", "args": ["--x"]}}}', "engine"),
                                 ('{"mcpServers": {"yantrik-os": {"command": "/opt/yantrik/bin/yos-mcp", "env": {"YOS_MCP_NO_TAINT": "1"}}}}', "engine"),
                                 ('{"mcpServers": {"yantrik-os": {"command": "/opt/yantrik/bin/yos-mcp", "args": [], "env": {}}}}', "plain"),
                                 ('{"mcpServers": {"yantrik-os": 7}}', "engine"), ('{"mcpServers": ["weather"]}', "engine"),
                                 ("{", "engine"), ("[" * 200_000, "engine"), ("[]", "engine"), ('{"mcpServers": 7}', "engine")):
                with open(path, "w") as f:
                    f.write(text)
                self.assertEqual(self.choice(env)[0], chosen, text)

    def test_reminders_still_to_be_given_keep_the_engine(self):
        now = time.time()

        def choice(*tasks, job=None, broken=False):
            with tempfile.TemporaryDirectory() as d:
                path = os.path.join(d, "mind.db")
                db = sqlite3.connect(path)
                db.execute("CREATE TABLE cognitive_nodes (kind TEXT, payload TEXT, tombstoned INTEGER)")
                db.execute("CREATE TABLE mind_horizon_jobs (goal_id TEXT, status TEXT)")
                db.execute("INSERT INTO cognitive_nodes VALUES ('belief', 'not looked at', 0)")
                for status, deadline, gone in tasks:
                    db.execute("INSERT INTO cognitive_nodes VALUES ('task', ?, ?)",
                               (json.dumps({"description": "s3cret", "status": status, "deadline": deadline}), gone))
                if job:
                    db.execute("INSERT INTO mind_horizon_jobs VALUES ('g', ?)", (job,))
                db.commit(); db.close()
                if broken:
                    with open(path, "wb") as f:
                        f.write(b"no database at all" * 99)
                chosen, said = self.choice({**self.HANDED, "YM_DB": path})
                self.assertNotIn("s3cret", said)
                return chosen

        self.assertEqual(self.choice({**self.HANDED, "YM_DB": "/nonexistent/mind.db"})[0], "plain", "a new machine")
        self.assertEqual(choice(), "plain")
        for status in ("Pending", "InProgress", "Blocked", "pending"):
            self.assertEqual(choice((status, now + 3600, 0)), "engine", status)
        self.assertEqual(choice(("Pending", now - 3600, 0)), "engine", "due while the machine was off: still given")
        self.assertEqual(choice(("Pending", now - 90_000, 0)), "plain", "older than the engine gives")
        self.assertEqual(choice(("Pending", None, 0)), "plain", "a task with no time rings for nobody")
        self.assertEqual(choice(("Completed", now + 3600, 0), ("Cancelled", now + 3600, 0), ("Pending", now + 3600, 1)), "plain")
        self.assertEqual((choice(job="pending"), choice(job="failed")), ("engine", "plain"))
        self.assertEqual(choice(broken=True), "engine", "what cannot be read may hold one")

    def test_a_value_that_is_neither_is_said_and_changes_nothing(self):
        self.assertEqual(self.choice({"YANTRIK_MIND_FRONT": "plian"})[0], "plain")
        chosen, said = self.choice({"YANTRIK_MIND_FRONT": "plian", "YM_TELEGRAM_TOKEN": "t"})
        self.assertEqual(chosen, "engine")
        self.assertIn("not plain or engine", said)

    def test_a_start_as_engine_is_still_an_exec_of_the_mind(self):
        calls = []
        env = {"YM_ENV_PATH": ""}
        real = (launch.os.execv, launch.os.getuid, launch.close_abstract_sockets, launch.os.environ.copy())
        launch.os.execv = lambda path, argv: calls.append((path, argv))
        launch.os.getuid = lambda: 999
        launch.close_abstract_sockets = lambda: None
        saved = dict(os.environ)
        os.environ["YANTRIK_MIND_FRONT"] = "engine"
        os.environ.pop("YM_ENV_PATH", None)
        try:
            launch.main()
        finally:
            launch.os.execv, launch.os.getuid, launch.close_abstract_sockets = real[:3]
            os.environ.clear()
            os.environ.update(saved)
        self.assertEqual(calls, [(launch.MIND, [launch.MIND])])

    def test_behind_a_front_the_engine_leaves_the_desktop_and_its_own_loops_off(self):
        env = launch.engine_env({"HOME": "/h", "OLLAMA_CLOUD_KEY": "k"})
        self.assertEqual(env["YM_HARNESS"], "off")
        for key in launch.BACKGROUND_OFF:
            self.assertEqual(env[key], "off", key)
        self.assertEqual(env["OLLAMA_CLOUD_KEY"], "k", "the engine keeps its own settings")

    def test_a_loop_the_person_turned_on_is_theirs_and_the_desktop_channel_is_not_negotiable(self):
        env = launch.engine_env({"YM_DMN": "on", "YM_HARNESS": "on"})
        self.assertEqual(env["YM_DMN"], "on")
        self.assertEqual(env["YM_HARNESS"], "off")

    def test_the_front_is_given_no_provider_key_and_no_unit_secret(self):
        env = launch.front_env({
            "PATH": "/usr/bin", "HOME": "/var/lib/yantrik-mind", "YANTRIK_MIND_RUN": "/run/yantrik-minds",
            "YM_ENV_PATH": "/var/lib/yantrik-mind/.config/yantrik-mind.env", "LANG": "C.UTF-8",
            "NVIDIA_API_KEY": "k", "OLLAMA_CLOUD_KEY": "k", "YM_GATEWAY_KEY": "k", "YM_DB": "/x", "HTTPS_PROXY": "p",
            "YM_TELEGRAM_TOKEN": "t", "YANTRIK_PERSON_UID": "1000"})
        self.assertEqual(sorted(env), ["HOME", "LANG", "PATH", "YANTRIK_MIND_RUN", "YM_ENV_PATH"])

    def test_the_switch_for_the_closing_reaches_the_front(self):
        # Set in the unit it did nothing on a machine (28 December): the front never got it.
        self.assertEqual(launch.front_env({"PATH": "/bin", "YANTRIK_MIND_CLOSING": "0", "OPENAI_API_KEY": "k"}),
                         {"PATH": "/bin", "YANTRIK_MIND_CLOSING": "0"})

    def test_plain_starts_the_engine_with_the_mind_args_and_the_front_under_python_isolated(self):
        real = launch.FRONT
        launch.FRONT = __file__
        got = []
        real_supervise, launch.supervise = launch.supervise, lambda commands, **k: got.append(commands) or 0
        try:
            self.assertEqual(launch.run_plain({"HOME": "/h", "PATH": "/p"}, ["--x"]), 0)
        finally:
            launch.FRONT, launch.supervise = real, real_supervise
        (engine, front), = got
        self.assertEqual(engine[1], [launch.MIND, "--x"])
        self.assertEqual(engine[2]["YM_HARNESS"], "off")
        self.assertEqual(front[1], [launch.PYTHON, "-I", __file__])
        self.assertNotIn("YM_HARNESS", front[2])


class Network(unittest.TestCase):
    """The unit starts without a network (#2152); only a line the engine opens once, at start, waits for one."""

    def waited(self, env, up_after=None, wait=30.0):
        now = [0.0]
        up = lambda: up_after is not None and now[0] >= up_after
        took = launch.wait_for_the_network(env, up=up, wait=wait, clock=lambda: now[0],
                                           pause=lambda s: now.__setitem__(0, now[0] + s))
        return took

    def config(self, servers):
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False)
        self.addCleanup(os.unlink, f.name)
        with f:
            json.dump({"mcpServers": servers}, f)
        return f.name

    def test_a_plain_mind_does_not_wait(self):
        ours = self.config({launch.DESKTOPS_SERVER: {"command": launch.DESKTOPS_BRIDGE}})
        for env in ({}, {"YM_TELEGRAM_TOKEN": "  "}, {"YM_MCP_CONFIG": ours}, {"YM_MCP_CONFIG": "/nonexistent"}):
            self.assertEqual(self.waited(env), 0.0)

    def test_a_line_of_its_own_waits_until_there_is_a_way_out(self):
        added = self.config({"elsewhere": {"url": "https://tools.example"}})
        for env in ({"YM_TELEGRAM_TOKEN": "x"}, {"YM_MCP_CONFIG": added}):
            self.assertEqual(self.waited(env, up_after=0), 0.0)
            self.assertAlmostEqual(self.waited(env, up_after=6), 6.0, delta=0.5)

    def test_it_never_waits_for_ever_and_five_starts_do_not_fit_into_the_units_minute(self):
        took = self.waited({"YM_TELEGRAM_TOKEN": "x"})
        self.assertTrue(launch.NETWORK_WAIT <= took < launch.NETWORK_WAIT + 1)
        self.assertGreater(4 * launch.NETWORK_WAIT, 60)

    def test_a_way_out_is_a_default_route(self):
        head = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n"
        near = "eth0\t0001A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\n"
        out = "eth0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\n"
        zero, some = "0" * 32, "fe80" + "0" * 28
        six = lambda dest, size, dev: " ".join([dest, size, zero, "00", zero, "00000400", "1", "0", "1", dev]) + "\n"
        for v4, v6, want in ((head, "", False), (head + near, "", False), (head + near + out, "", True),
                             ("", six(some, "40", "eth0"), False), ("", six(zero, "00", "lo"), False),
                             ("", six(zero, "00", "eth0"), True)):
            with tempfile.TemporaryDirectory() as d:
                for name, text in (("4", v4), ("6", v6)):
                    with open(os.path.join(d, name), "w", encoding="ascii") as f:
                        f.write(text)
                self.assertIs(launch.way_out(os.path.join(d, "4"), os.path.join(d, "6")), want, (v4, v6))
        self.assertIs(launch.way_out("/nonexistent", "/nonexistent"), False)


class Fallback(unittest.TestCase):
    """A front that cannot start must not take memory and reminders down (#1910, round 2, point 4)."""

    def run_plain(self, outcomes, times=None, front="present", env=None):
        """run_plain with a supervise that plays `outcomes` ((code, info) each), a clock, and an exec
        that is recorded. Returns (result, supervised, execs, said)."""
        import io
        from contextlib import redirect_stderr
        supervised, execs = [], []
        plays = list(outcomes)
        ticks = iter(times or [0.0] * 50)

        def supervise(commands, info=None, **kw):
            supervised.append(commands)
            code, said = plays.pop(0)
            info.update(said)
            return code

        real = (launch.supervise, launch.FRONT)
        launch.supervise = supervise
        launch.FRONT = __file__ if front == "present" else "/nonexistent/yantrik_mind.py"
        err = io.StringIO()
        try:
            with redirect_stderr(err):
                result = launch.run_plain(dict(env or {"HOME": "/h", "PATH": "/p"}), ["--x"],
                                          clock=lambda: next(ticks), pause=0,
                                          execve=lambda path, argv, e: execs.append((path, argv, e)) or "exec")
        finally:
            launch.supervise, launch.FRONT = real
        return result, supervised, execs, err.getvalue()

    FRONT_ENDED = (1, {"ended": "the front"})

    def test_three_front_failures_within_a_minute_leave_the_engine_answering_itself(self):
        result, supervised, execs, said = self.run_plain([self.FRONT_ENDED] * 3, times=[0, 10, 20])
        self.assertEqual(len(supervised), 3)
        self.assertEqual(result, "exec", "the unit is not told to restart: the launcher becomes the engine")
        (path, argv, env), = execs
        self.assertEqual((path, argv), (launch.MIND, [launch.MIND, "--x"]))
        self.assertNotIn("YM_HARNESS", env, "the engine answers the desktop itself, as in `engine`")
        for key in launch.BACKGROUND_OFF:
            self.assertNotIn(key, env, key)
        self.assertEqual(sum(1 for line in said.splitlines() if "front" in line and "engine answers" in line), 1,
                         "one plain line in the log")

    def test_failures_spread_over_more_than_a_minute_do_not_count_together(self):
        result, supervised, execs, _ = self.run_plain(
            [self.FRONT_ENDED] * 4 + [(0, {"asked": True})], times=[0, 40, 80, 120])
        self.assertEqual((result, execs, len(supervised)), (0, [], 5))

    def test_the_engine_ending_is_the_units_to_restart_as_before(self):
        result, supervised, execs, _ = self.run_plain([(3, {"ended": "the engine"})])
        self.assertEqual((result, execs, len(supervised)), (3, [], 1))

    def test_a_stop_ends_the_launcher_and_starts_nothing_again(self):
        result, supervised, execs, _ = self.run_plain([(0, {"asked": True})])
        self.assertEqual((result, execs, len(supervised)), (0, [], 1))

    def test_a_front_that_is_not_there_is_the_engine_answering_and_one_line(self):
        result, supervised, execs, said = self.run_plain([], front="absent")
        self.assertEqual((result, supervised), ("exec", []))
        self.assertEqual(len(execs), 1)
        self.assertNotIn("YM_HARNESS", execs[0][2])
        self.assertEqual(len([l for l in said.splitlines() if l.strip()]), 1)

    def test_a_front_that_cannot_start_counts_as_a_failure_of_the_front(self):
        real = launch.subprocess.Popen
        info = {}

        def popen(argv, **kw):
            if argv[0] == "/nonexistent":
                raise FileNotFoundError(2, "No such file or directory")
            return real(argv, **kw)

        launch.supervise([("the engine", [sys.executable, "-c", "import time; time.sleep(30)"], {}),
                          ("the front", ["/nonexistent"], {})], grace=2.0, popen=popen, poll=0.05, info=info)
        self.assertEqual(info.get("ended"), "the front")

    def test_a_process_that_ended_is_named_and_a_stop_is_marked(self):
        info = {}
        launch.supervise([("the engine", [sys.executable, "-c", "import time; time.sleep(30)"], {}),
                          ("the front", [sys.executable, "-c", "raise SystemExit(4)"], {})],
                         grace=2.0, poll=0.05, info=info)
        self.assertEqual(info, {"ended": "the front"})


class EngineBehindAFront(unittest.TestCase):
    def test_the_two_calls_to_a_model_that_cannot_be_switched_off_are_pushed_far_out(self):
        env = launch.engine_env({"YM_RESOLVE_SECS": "60", "YM_PROFILE_REFRESH_SECS": "60"})
        for key in ("YM_RESOLVE_SECS", "YM_PROFILE_REFRESH_SECS"):
            self.assertGreaterEqual(int(env[key]), 10 ** 8, key)
        self.assertGreaterEqual(int(launch.engine_env({})["YM_RESOLVE_SECS"]), 10 ** 8)

    def test_the_telegram_token_is_not_given_to_an_engine_behind_a_front(self):
        env = launch.engine_env({"YM_TELEGRAM_TOKEN": "123:abc", "HOME": "/h"})
        self.assertNotIn("YM_TELEGRAM_TOKEN", env, "removed, not emptied: an empty one is still a token to the engine")
        self.assertEqual(env["HOME"], "/h")


# A stand-in for either process: it writes its pid, then runs for `life` seconds (or until it
# is told to end, unless `deaf`, which ignores the polite signal as a stuck process does).
STAND_IN = textwrap.dedent("""
    import os, signal, sys, time
    name, directory, life, deaf = sys.argv[1], sys.argv[2], float(sys.argv[3]), sys.argv[4] == "deaf"
    if deaf:
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
    with open(os.path.join(directory, name), "w") as f:
        f.write(str(os.getpid()))
    end = time.time() + life
    while time.time() < end:
        time.sleep(0.05)
    sys.exit(7 if name == "front" else 0)
""")

# The launcher's own loop, as its own process, so that a stop is a real signal to a real process.
DRIVER = textwrap.dedent("""
    import importlib.machinery, importlib.util, sys
    loader = importlib.machinery.SourceFileLoader("mind_launch", sys.argv[1])
    spec = importlib.util.spec_from_loader("mind_launch", loader)
    launch = importlib.util.module_from_spec(spec)
    loader.exec_module(launch)
    directory, engine_life, front_life, deaf, grace = sys.argv[2:7]
    script = directory + "/stand_in.py"
    sys.exit(launch.supervise([
        ("the engine", [sys.executable, script, "engine", directory, engine_life, deaf], {}),
        ("the front", [sys.executable, script, "front", directory, front_life, deaf], {}),
    ], grace=float(grace), poll=0.05))
""")


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    try:
        with open("/proc/%d/stat" % pid) as f:
            return f.read().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError:
        return False
    return True


def describe_process(pid):
    """What a process is doing, for a failure message: its state, its parent and what it waits on."""
    try:
        with open("/proc/%d/status" % pid) as f:
            fields = dict(line.split(":", 1) for line in f if ":" in line)
        try:
            with open("/proc/%d/wchan" % pid) as f:
                wchan = f.read().strip() or "-"
        except OSError as exc:
            wchan = "unreadable (%s)" % (exc.strerror or exc)
        return "pid %d: State:%s PPid:%s wchan:%s" % (
            pid, fields.get("State", "?").strip(), fields.get("PPid", "?").strip(), wchan)
    except OSError:
        return "pid %d: gone" % pid


class SaidAttached(unittest.TestCase):
    """`yantrik-update install-mind` waits for the Mind to say it is attached, and takes the install back when it does not (#2128)."""

    def test_the_update_knows_the_line_of_the_front_and_the_engines(self):
        with open(os.path.join(HERE, "yantrik-update"), encoding="utf-8") as f:
            line = re.search(r"^MIND_ATTACHED='(.*)'$", f.read(), re.M).group(1)
        with open(os.path.join(HERE, "../../harnesses/lib/yantrik_harness.py"), encoding="utf-8") as f:
            client = f.read()
        # What the front really writes: the client's words behind the front's name.
        self.assertIn('self.log("attached as `%s`" % self.id)', client)
        self.assertRegex("[mind] attached as `mind`", line)
        self.assertRegex("[harness] attached to the desktop", line)
        for other in ("[mind] could not attach: harness.attach: [Errno 111]", "[harness] desktop channel disabled (YM_HARNESS=off)",
                      "said: [mind] attached as `mind`", "[pi] attached as `pi`"):
            self.assertNotRegex(other, line)


class DieWithTheLauncher(unittest.TestCase):
    """The step each child takes before it starts (#1955): it says when it cannot be tied to the
    launcher, and it ends itself when the launcher is already gone."""

    def run_step(self, prctl_result, ppid, launcher=1234):
        said, killed = [], []
        launch._die_with_the_launcher(
            launcher,
            prctl=lambda: prctl_result,
            getppid=lambda: ppid,
            kill_self=lambda: killed.append(True),
            say=said.append,
        )
        return said, killed

    def test_a_working_prctl_and_a_present_launcher_say_nothing_and_end_nothing(self):
        self.assertEqual(self.run_step(0, 1234), ([], []))

    def test_a_failing_prctl_is_said_on_stderr(self):
        said, killed = self.run_step(OSError(22, "Invalid argument"), 1234)
        self.assertEqual(len(said), 1)
        self.assertIn("Invalid argument", said[0])
        self.assertIn("PR_SET_PDEATHSIG", said[0])
        self.assertEqual(killed, [], "the launcher is there, so the child goes on")

    def test_a_launcher_already_gone_ends_the_child(self):
        said, killed = self.run_step(0, 1)       # re-parented to init: the launcher died first
        self.assertEqual(killed, [True])

    def test_a_failing_prctl_and_a_gone_launcher_say_it_and_end_the_child(self):
        said, killed = self.run_step(OSError(22, "Invalid argument"), 1)
        self.assertEqual((len(said), killed), (2, [True]), "both are said: the failed call and the gone launcher")

    def test_the_real_step_ties_a_real_child_to_its_parent(self):
        # A real fork: the child asks the kernel, and says what the kernel answered.
        launch_pid = os.getpid()
        r, w = os.pipe()
        pid = os.fork()
        if pid == 0:
            os.close(r)
            try:
                launch._die_with_the_launcher(launch_pid)
                os.write(w, b"ok")
            finally:
                os._exit(0)
        os.close(w)
        self.assertEqual(os.read(r, 8), b"ok")
        os.waitpid(pid, 0)

    def test_a_dead_launcher_says_what_still_runs(self):
        text = None
        proc = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"])
        try:
            text = describe_process(proc.pid)
        finally:
            proc.kill()
            proc.wait()
        self.assertIn("State:", text)
        self.assertIn("PPid:", text)
        self.assertIn("wchan", text)
        self.assertIn("gone", describe_process(proc.pid))


class Supervisor(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="mind-launch-")
        with open(os.path.join(self.dir, "stand_in.py"), "w") as f:
            f.write(STAND_IN)
        self.driver = None

    def tearDown(self):
        for name in ("engine", "front"):
            pid = self.pid(name)
            if pid and alive(pid):
                try:
                    os.kill(pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass        # it ended by itself between the look and the kill, as it should
        if self.driver and self.driver.poll() is None:
            self.driver.kill()

    def start(self, engine_life, front_life, deaf="polite", grace=5.0):
        self.driver = subprocess.Popen([sys.executable, "-c", DRIVER, os.path.join(HERE, "yantrik-mind-launch"),
                                        self.dir, str(engine_life), str(front_life), deaf, str(grace)])
        deadline = time.time() + 10
        while time.time() < deadline and not (self.pid("engine") and self.pid("front")):
            time.sleep(0.02)
        self.assertTrue(self.pid("engine") and self.pid("front"), "both started")

    def pid(self, name):
        try:
            with open(os.path.join(self.dir, name)) as f:
                return int(f.read() or 0)
        except (OSError, ValueError):
            return 0

    def gone(self, *names, within=8.0):
        deadline = time.time() + within
        while time.time() < deadline and any(alive(self.pid(n)) for n in names):
            time.sleep(0.05)
        return [n for n in names if alive(self.pid(n))]

    def test_one_dying_ends_the_other_and_the_unit_is_told_to_restart(self):
        self.start(engine_life=60, front_life=0.5)
        code = self.driver.wait(timeout=15)
        self.assertEqual(code, 7, "the front's own status: not a clean stop")
        self.assertEqual(self.gone("engine", "front"), [])

    def test_the_engine_dying_ends_the_front_too(self):
        self.start(engine_life=0.5, front_life=60)
        code = self.driver.wait(timeout=15)
        self.assertEqual(code, 1, "it was meant to run forever, so even a clean exit is a failure")
        self.assertEqual(self.gone("engine", "front"), [])

    def test_a_stop_ends_both_and_leaves_nothing_behind(self):
        self.start(engine_life=60, front_life=60)
        self.driver.send_signal(signal.SIGTERM)
        self.assertEqual(self.driver.wait(timeout=15), 0)
        self.assertEqual(self.gone("engine", "front"), [])

    def test_both_slow_to_end_are_killed_after_the_grace_and_the_stop_still_finishes(self):
        self.start(engine_life=60, front_life=60, deaf="deaf", grace=0.6)
        started = time.time()
        self.driver.send_signal(signal.SIGTERM)
        self.assertEqual(self.driver.wait(timeout=15), 0)
        self.assertLess(time.time() - started, 5.0)
        self.assertEqual(self.gone("engine", "front", within=3.0), [])

    def test_the_launcher_killed_outright_takes_both_with_it(self):
        self.start(engine_life=60, front_life=60)
        self.driver.kill()
        self.driver.wait(timeout=5)
        left = self.gone("engine", "front")
        self.assertEqual(left, [], "still running after the launcher was killed: " +
                         "; ".join(describe_process(self.pid(n)) for n in left))

    def test_a_process_that_cannot_start_ends_the_other_and_fails(self):
        real = launch.subprocess.Popen
        started = []

        def popen(argv, **kw):
            if argv[0] == "/nonexistent":
                raise FileNotFoundError(2, "No such file or directory")
            proc = real(argv, **kw)
            started.append(proc)
            return proc

        code = launch.supervise([("the engine", [sys.executable, "-c", "import time; time.sleep(30)"], {}),
                                 ("the front", ["/nonexistent"], {})], grace=2.0, popen=popen, poll=0.05)
        self.assertEqual(code, 1)
        for proc in started:
            self.assertIsNotNone(proc.wait(timeout=5))


if __name__ == "__main__":
    unittest.main(verbosity=2)
