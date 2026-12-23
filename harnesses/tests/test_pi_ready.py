"""A Pi that is already there (#1882, part 1): started at the +, found ready by the next message.

Against the fake `pi --mode rpc`, through the real `Harness` and `PerConversation`. What is held
to: one waiting process at most, no prompt and no tool before a message, the same start as a turn
would make or else it is ended, taken once, and gone with the adapter, Private mode or a kill.
"""

import json
import os
import sys
import tempfile
import threading
import time
import unittest

import support
from support import FAKE_PI, FakeDesktop, wait_for

from yantrik_harness import Harness, Turn
import yantrik_pi
from yantrik_pi import PiConfig, PiMind

A, B = "c-aaaaaa", "c-bbbbbb"
TOKEN_A, TOKEN_B = "a" * 32, "b" * 32


def alive(pid):
    try:
        os.kill(pid, 0)
    except OSError:
        return False
    try:  # a zombie is not alive
        with open("/proc/%d/stat" % pid) as handle:
            return handle.read().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError:
        return True


@unittest.skipUnless(support.HAS_UNIX_SOCKETS, "the harness socket is a unix socket")
class WaitingPiTests(unittest.TestCase):
    def setUp(self):
        self.desktop = FakeDesktop()
        self.desktop.holds = True
        self.addCleanup(self.desktop.stop)
        self.work = tempfile.mkdtemp(prefix="fake-pi-")

    def config(self, scenario="text", **extra):
        config = {"silence_timeout": 10.0, "settled_grace": 0.3, "extension": "",
                  "command": [sys.executable, FAKE_PI, scenario],
                  "env": {"FAKE_PI_ENV_DUMP": os.path.join(self.work, "env"),
                          "FAKE_PI_ARGV_DUMP": os.path.join(self.work, "argv"),
                          "FAKE_PI_COMMANDS_DUMP": os.path.join(self.work, "commands"),
                          "FAKE_PI_PROMPTS_DUMP": os.path.join(self.work, "prompts")}}
        config.update(extra)
        return PiConfig(config)

    def start(self, config=None):
        self.config_ = config or self.config()
        self.handler = yantrik_pi.handler(self.config_, log=lambda message: None)
        self.addCleanup(self.handler.close)
        self.harness = Harness("pi", "Pi", self.handler, address=self.desktop.path, tools=True,
                               poll_interval=0.02, retry_seconds=0.2, heartbeat_seconds=30.0,
                               log=lambda message: None)
        thread = threading.Thread(target=self.harness.run, daemon=True)
        thread.start()
        self.addCleanup(thread.join, 5)
        self.addCleanup(self.harness.stop)
        self.assertTrue(wait_for(lambda: bool(self.desktop.attachments)), "never attached")

    def dump(self, name):
        path = os.path.join(self.work, name)
        if not os.path.exists(path):
            return []
        with open(path, encoding="utf-8") as handle:
            return [json.loads(line) for line in handle if line.strip()]

    def plus(self, conversation=A, token=TOKEN_A):
        turn = self.desktop.ask("/new", conversation=conversation, agent_token=token)
        self.assertEqual(self.desktop.wait_closed(turn)[1], "complete")

    def say(self, text="hello", conversation=A, token=TOKEN_A):
        turn = self.desktop.ask(text, conversation=conversation, agent_token=token)
        self.assertEqual(self.desktop.wait_closed(turn, timeout=8)[1], "complete")
        return turn

    def running(self):
        return [p["pid"] for p in self.dump("env") if alive(p["pid"])]

    def test_the_plus_starts_one_pi_and_it_does_nothing_until_a_message_comes(self):
        self.start()
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.dump("env")) == 1), "no pi was made ready")
        time.sleep(0.4)
        self.assertEqual(self.dump("prompts"), [])
        self.assertEqual(self.dump("commands"), [], "nothing is sent to a pi that waits")
        self.assertEqual(len(self.running()), 1)
        turn = self.say()
        self.assertEqual(len(self.dump("env")), 1, "the message started another instead of using it")
        self.assertEqual([p["pid"] for p in self.dump("prompts")], [self.dump("env")[0]["pid"]])
        self.assertEqual(self.dump("env")[0]["token"], TOKEN_A)
        # No idle check, no reload: nothing but the prompt was sent to it.
        self.assertEqual([c["type"] for c in self.dump("commands")], ["prompt"])
        self.assertIn("windows", self.desktop.text(turn))

    def test_it_is_taken_once_the_next_message_after_that_is_the_same_pi_as_ever(self):
        self.start()
        self.plus()
        self.say("one")
        self.say("two")
        self.assertEqual(len(self.dump("env")), 1)
        self.assertEqual(len({p["pid"] for p in self.dump("prompts")}), 1)
        self.plus()
        self.say("three")
        self.assertEqual(len(self.dump("env")), 2, "the + after it did not make a new one")

    def test_two_quick_plus_presses_leave_one(self):
        self.start()
        first = self.desktop.ask("/new", conversation=A, agent_token=TOKEN_A)
        second = self.desktop.ask("/new", conversation=A, agent_token=TOKEN_A)
        self.desktop.wait_closed(first)
        self.desktop.wait_closed(second)
        self.assertTrue(wait_for(lambda: len(self.running()) == 1, timeout=5))
        time.sleep(0.3)
        self.assertEqual(len(self.running()), 1, "more than one waits")
        self.say()
        self.assertEqual(len(self.running()), 1)

    def test_one_waits_in_all_for_the_chat_opened_last(self):
        self.start()
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.running()) == 1))
        first = self.running()[0]
        self.desktop.wait_closed(self.desktop.ask("/new", conversation=B, agent_token=TOKEN_B))
        self.assertTrue(wait_for(lambda: len(self.running()) == 1 and self.running()[0] != first, timeout=5))
        self.assertFalse(alive(first), "two chats kept a waiting pi each")
        self.say()  # the first chat still answers: its message starts one, as before
        self.assertEqual(len(self.dump("prompts")), 1)

    def test_a_plus_and_a_message_at_once(self):
        self.start()
        plus = self.desktop.ask("/new", conversation=A, agent_token=TOKEN_A)
        message = self.desktop.ask("hello", conversation=A, agent_token=TOKEN_A)
        self.desktop.wait_closed(plus)
        self.assertEqual(self.desktop.wait_closed(message, timeout=8)[1], "complete")
        self.assertIn("windows", self.desktop.text(message))
        self.assertEqual(len(self.running()), 1)
        self.assertEqual(len(self.dump("prompts")), 1)

    def test_a_message_never_fails_because_of_the_pi_it_replaced(self):
        # The end of a process that was left behind must not read as the new one dying.
        self.start()
        for _ in range(5):
            self.plus()
            self.config_.model = "other-%d" % _
            self.say()
        self.assertEqual(len(self.dump("prompts")), 5)

    def test_a_change_of_model_while_it_waits_ends_it_and_the_turn_starts_as_now(self):
        self.start()
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.dump("env")) == 1))
        waiting = self.dump("env")[0]["pid"]
        self.config_.model = "a-different-model"
        self.say()
        self.assertTrue(wait_for(lambda: not alive(waiting), timeout=5), "the stale pi was kept")
        started = self.dump("env")
        self.assertEqual(len(started), 2)
        self.assertEqual(self.dump("prompts")[0]["pid"], started[1]["pid"])
        self.assertIn("a-different-model", self.dump("argv")[1])
        self.assertNotIn("a-different-model", self.dump("argv")[0])

    def test_a_changed_setting_in_the_environment_ends_it_too(self):
        self.start()
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.dump("env")) == 1))
        waiting = self.dump("env")[0]["pid"]
        self.config_.env["SOMETHING_CHANGED"] = "1"
        self.say()
        self.assertTrue(wait_for(lambda: not alive(waiting), timeout=5))
        self.assertEqual(self.dump("prompts")[0]["pid"], self.dump("env")[1]["pid"])

    def test_a_different_agent_token_is_not_served_by_it(self):
        self.start()
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.dump("env")) == 1))
        self.say(token="c" * 32)
        started = self.dump("env")
        self.assertEqual([p["token"] for p in started], [TOKEN_A, "c" * 32])
        self.assertEqual(self.dump("prompts")[0]["pid"], started[1]["pid"])

    def test_private_mode_ends_the_waiting_pi_and_the_plus_after_it_makes_another(self):
        self.start()
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.running()) == 1))
        waiting = self.running()[0]
        self.desktop.holds = False  # polls are answered at once with nothing: the desktop is paused
        self.assertTrue(wait_for(lambda: not alive(waiting), timeout=5), "a waiting pi outlived Private")
        self.desktop.holds = True
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.running()) == 1, timeout=5))
        self.assertNotEqual(self.running()[0], waiting)
        self.say()
        self.assertEqual(len(self.dump("prompts")), 1)

    def test_the_waiting_pi_that_died_is_replaced_and_the_person_sees_no_error(self):
        self.start()
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.dump("env")) == 1))
        waiting = self.dump("env")[0]["pid"]
        os.kill(waiting, 9)
        self.assertTrue(wait_for(lambda: not alive(waiting), timeout=5))
        time.sleep(0.2)
        turn = self.say()
        self.assertNotIn("exited", self.desktop.text(turn))
        self.assertEqual(len(self.dump("env")), 2)
        self.assertEqual(self.dump("prompts")[0]["pid"], self.dump("env")[1]["pid"])

    def test_ending_the_conversation_ends_the_waiting_pi(self):
        self.start()
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.running()) == 1))
        waiting = self.running()[0]
        self.desktop.stop_agent(conversation=A)
        self.assertTrue(wait_for(lambda: not alive(waiting), timeout=8), "an orphan was left")

    def test_closing_the_adapter_ends_the_waiting_pi(self):
        self.start()
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.running()) == 1))
        waiting = self.running()[0]
        self.handler.close()
        self.assertTrue(wait_for(lambda: not alive(waiting), timeout=5))

    def test_a_pi_does_not_outlive_an_adapter_that_was_killed(self):
        # The adapter's death closes the pipes it was given; a pi reads its commands from stdin
        # and so ends at EOF. Played here with a real, separate process.
        import subprocess
        script = os.path.join(self.work, "adapter.py")
        with open(script, "w") as handle:
            handle.write(
                "import sys, time\nsys.path.insert(0, %r)\nsys.path.insert(0, %r)\n"
                "import yantrik_pi\nfrom yantrik_harness import Turn\n"
                "config = yantrik_pi.PiConfig({'command': [sys.executable, %r, 'text'], 'extension': '',"
                " 'env': {'FAKE_PI_ENV_DUMP': %r}})\n"
                "mind = yantrik_pi.PiMind(config, token='t' * 32, conversation='c-kill11')\n"
                "turn = Turn(None, 's', 1, '/new', conversation='c-kill11', agent_token='t' * 32)\n"
                "mind.prepare(turn)\nprint('ready', flush=True)\ntime.sleep(60)\n"
                % (os.path.dirname(yantrik_pi.__file__), os.path.dirname(support.__file__),
                   FAKE_PI, os.path.join(self.work, "env")))
        adapter = subprocess.Popen([sys.executable, script], stdout=subprocess.PIPE, text=True)
        self.addCleanup(adapter.kill)
        self.assertEqual(adapter.stdout.readline().strip(), "ready")
        self.assertTrue(wait_for(lambda: len(self.dump("env")) == 1))
        waiting = self.dump("env")[0]["pid"]
        self.assertTrue(alive(waiting))
        adapter.kill()
        adapter.wait()
        self.assertTrue(wait_for(lambda: not alive(waiting), timeout=5), "an orphan pi was left")

    def test_a_turn_in_one_chat_while_another_is_opened(self):
        self.start()
        self.plus(A, TOKEN_A)
        self.say("one", A, TOKEN_A)
        self.plus(B, TOKEN_B)           # a second chat is opened
        self.assertTrue(wait_for(lambda: len(self.dump("env")) == 2))
        self.say("two", A, TOKEN_A)     # the first goes on with its own
        started = {p["token"]: p["pid"] for p in self.dump("env")}
        self.assertEqual(self.dump("prompts")[1]["pid"], started[TOKEN_A])
        self.assertEqual(len(self.dump("env")), 2, "a turn in A took B's waiting pi or made another")
        self.say("three", B, TOKEN_B)
        self.assertEqual(self.dump("prompts")[2]["pid"], started[TOKEN_B])
        self.assertEqual(len(self.dump("env")), 2)

    def test_the_waiting_pi_has_the_directory_and_env_of_a_started_one(self):
        self.start()
        self.plus()
        self.assertTrue(wait_for(lambda: len(self.dump("env")) == 1))
        waiting = self.dump("env")[0]
        self.say("a")
        self.plus()  # a second one, started by the same path, after a turn
        self.assertTrue(wait_for(lambda: len(self.dump("env")) == 2))
        self.assertEqual(waiting["cwd"], self.dump("env")[1]["cwd"])
        self.assertEqual(waiting["token"], self.dump("env")[1]["token"])


class StartSpecTests(unittest.TestCase):
    """The guard and the lease rule: what a leased turn would start is what the waiting Pi has."""

    def mind(self):
        config = PiConfig({"command": [sys.executable, FAKE_PI, "text"], "extension": ""})
        return PiMind(config, log=lambda m: None, token="t" * 32, conversation="c-spec11")

    def test_a_waiting_pi_answers_no_guard_question_until_a_turn_takes_it(self):
        mind = self.mind()
        self.addCleanup(mind.close)
        h = Harness("pi", "Pi", mind, log=lambda _: None)
        h._leases = True
        new = Turn(h, "s", 1, "/new", conversation="c-spec11", agent_token="t" * 32)
        new.lease = {"proof": "p", "generation": 1, "agent_token": "t" * 32}
        mind.prepare(new)
        self.assertIsNotNone(mind._standby)
        self.assertTrue(mind._standby[2], "the guard was not wired")
        self.assertIsNone(mind._turn, "a waiting pi holds no turn")
        self.assertFalse(mind.proc.guard("guard_ready"))
        self.assertFalse(mind.proc.guard("tool_guard"))
        message = Turn(h, "s", 2, "hi", conversation="c-spec11", agent_token="t" * 32)
        message.lease = {"proof": "q", "generation": 1, "agent_token": "t" * 32}
        self.assertTrue(mind._take_standby(message))
        self.assertEqual(mind.proc.guard, mind._record_guard)
        self.assertIsNone(mind._standby, "taken twice")
        self.assertFalse(mind._take_standby(message))

    def test_a_pi_without_a_lease_is_not_taken_by_a_leased_turn_and_the_other_way_round(self):
        for waiting_leased in (False, True):
            mind = self.mind()
            self.addCleanup(mind.close)
            h = Harness("pi", "Pi", mind, log=lambda _: None)
            new = Turn(h, "s", 1, "/new", conversation="c-spec11", agent_token="t" * 32)
            if waiting_leased:
                new.lease = {"proof": "p", "generation": 1, "agent_token": "t" * 32}
            mind.prepare(new)
            started = mind.proc.proc
            message = Turn(h, "s", 2, "hi", conversation="c-spec11", agent_token="t" * 32)
            if not waiting_leased:
                message.lease = {"proof": "q", "generation": 1, "agent_token": "t" * 32}
            self.assertFalse(mind._take_standby(message))
            self.assertTrue(wait_for(lambda: started.poll() is not None), "the unfit pi was kept")

    def test_a_mind_that_is_busy_makes_none(self):
        mind = self.mind()
        self.addCleanup(mind.close)
        h = Harness("pi", "Pi", mind, log=lambda _: None)
        mind._turn = Turn(h, "s", 1, "working", conversation="c-spec11")
        mind.prepare(Turn(h, "s", 2, "/new", conversation="c-spec11"))
        self.assertIsNone(mind._standby)
        self.assertFalse(mind.proc.alive)


if __name__ == "__main__":
    unittest.main()
