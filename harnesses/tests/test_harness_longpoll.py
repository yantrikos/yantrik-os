"""The poll loop against a desktop that may hold its polls (#1615): `python3 -m unittest discover harnesses/tests`.

The loop is driven with a scripted `_call` and a clock the test moves, so no test sleeps or
opens a socket: what is asserted is what the client sends and how long it waits between polls.
"""

import json
import os
import socket
import tempfile
import threading
import time
import unittest
from unittest import mock

import support  # noqa: F401  (puts the library on the path)

import yantrik_harness
from yantrik_harness import Handler, Harness, HarnessError


class Quiet(Handler):
    def answer(self, turn):
        return ""


class Spy(threading.Event):
    """An event that records every wait and never blocks."""

    def __init__(self):
        super().__init__()
        self.waits = []

    def wait(self, timeout=None):
        if threading.current_thread().name == "harness-heartbeat":
            return super().wait(0.05)  # the heartbeat is not what is measured
        self.waits.append(timeout)
        return self.is_set()


class Script:
    """Scripted answers to `_call`, each `(seconds the poll was held, reply or HarnessError)`."""

    def __init__(self, harness, answers):
        self.harness = harness
        self.answers = list(answers)
        self.polls = []
        self.now = 0.0
        harness._clock = lambda: self.now

    def call(self, address, method, params, timeout=None, track=None):
        if method == yantrik_harness.ATTACH:
            return {"session": "s2"}
        if method != yantrik_harness.POLL:
            return {}
        self.polls.append((dict(params), timeout))
        if not self.answers:
            self.harness.stop()
            self.now += 25.0  # the last poll is held, so it is not paced
            return {}
        held, reply = self.answers.pop(0)
        self.now += held
        if isinstance(reply, Exception):
            raise reply
        return reply


def run(answers, **kwargs):
    harness = Harness("test", "Test", Quiet(), address="/nowhere", log=lambda m: None,
                      heartbeat_seconds=60.0, **kwargs)
    harness._stopping = Spy()
    harness.session = "s1"
    script = Script(harness, answers)
    with mock.patch.object(yantrik_harness, "call", script.call):
        harness.run()
    return harness, script


class LongPollClientTests(unittest.TestCase):
    def test_a_poll_asks_the_host_to_hold_it(self):
        _, script = run([(25.0, {})])
        params, timeout = script.polls[0]
        self.assertIs(params["wait"], True)
        self.assertEqual(params["session"], "s1")
        self.assertGreater(timeout, yantrik_harness.HOLD_SECONDS)

    def test_an_empty_answer_after_a_held_poll_polls_again_with_no_sleep(self):
        harness, script = run([(25.0, {}), (25.0, {"initiative": {"quiet": False}}), (25.0, {})])
        self.assertEqual(len(script.polls), 4)
        self.assertEqual(harness._stopping.waits, [], "slept between held polls")

    def test_an_old_host_that_answers_at_once_is_paced_as_before(self):
        harness, script = run([(0.0, {}), (0.01, {}), (0.0, {})], poll_interval=0.2)
        self.assertEqual(len(script.polls), 4)
        self.assertEqual(harness._stopping.waits, [0.2, 0.2, 0.2])

    def test_a_fast_answer_that_says_something_is_not_paced(self):
        harness, _ = run([(0.0, {"cancelled": [9]}), (0.0, {})], poll_interval=0.2)
        self.assertEqual(harness._stopping.waits, [0.2], "only the empty one is paced")

    def test_an_error_backs_off_one_second_then_attaches_again(self):
        harness, script = run([(0.0, HarnessError("gone", gone=True)), (25.0, {})], retry_seconds=5.0)
        self.assertEqual(harness._stopping.waits, [1.0])
        self.assertEqual(script.polls[1][0]["session"], "s2")


class HeldDesktop:
    """A desktop that holds every poll and never answers it, and answers the rest at once."""

    def __init__(self):
        self.dir = tempfile.mkdtemp(prefix="yantrik-held-")
        self.path = os.path.join(self.dir, "harness.sock")
        self.methods = []
        self.release = threading.Event()
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(self.path)
        self.server.listen(8)
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self):
        while True:
            try:
                conn, _ = self.server.accept()
            except OSError:
                return
            threading.Thread(target=self._serve, args=(conn,), daemon=True).start()

    def _serve(self, conn):
        with conn:
            request = json.loads(conn.makefile("rb").readline())
            self.methods.append(request["method"])
            if request["method"] == "harness.poll":
                self.release.wait(30)
                return
            result = {"session": "held"} if request["method"] == "harness.attach" else {}
            conn.sendall(json.dumps({"jsonrpc": "2.0", "id": 1, "result": result}).encode() + b"\n")

    def close(self):
        self.release.set()
        self.server.close()


class StopTests(unittest.TestCase):
    def test_stop_ends_a_held_poll_and_still_detaches(self):
        desktop = HeldDesktop()
        self.addCleanup(desktop.close)
        harness = Harness("test", "Test", Quiet(), address=desktop.path, log=lambda m: None,
                          heartbeat_seconds=60.0)
        runner = threading.Thread(target=harness.run, daemon=True)
        runner.start()
        deadline = time.monotonic() + 5
        while desktop.methods.count("harness.poll") < 1 and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertIn("harness.poll", desktop.methods, "never polled")
        started = time.monotonic()
        harness.stop()
        runner.join(5)
        self.assertFalse(runner.is_alive(), "stop did not end the loop while a poll was held")
        self.assertLess(time.monotonic() - started, 3.0)
        self.assertIn("harness.detach", desktop.methods, "shutdown did not detach")


if __name__ == "__main__":
    unittest.main()
