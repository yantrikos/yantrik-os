"""The generic half, against a desktop that remembers: `python3 -m unittest discover harnesses/tests`.

Every test here is about the one rule the desktop actually enforces — a turn that was handed over
is owed exactly one `complete` or `fail` — and about the two things a harness gets wrong when it
is written again from scratch: it stops breathing while it works, and it swallows the message that
arrives while it is working.
"""

import json
import shutil
import os
import tempfile
import threading
import time
import unittest
from pathlib import Path

import support
from support import FakeDesktop, recording_turn, said, wait_for

import yantrik_harness
from yantrik_harness import Handler, Harness, tool_trail


class Echo(Handler):
    def answer(self, turn):
        turn.emit("You said: ")
        turn.emit(turn.text)


class Silent(Handler):
    def answer(self, turn):
        return


class Raising(Handler):
    def answer(self, turn):
        raise ValueError("my model is not loaded")


class SaysThenRaises(Handler):
    def answer(self, turn):
        turn.tool("os_act", {"app": "files"})
        raise ValueError("the account refused this")


class Slow(Handler):
    def __init__(self, seconds=1.0):
        self.seconds = seconds
        self.started = threading.Event()
        self.release = threading.Event()

    def answer(self, turn):
        self.started.set()
        self.release.wait(self.seconds)
        turn.emit("done")


class Waiting(Handler):
    """Emits nothing and waits to be stopped."""

    def __init__(self):
        self.started = threading.Event()
        self.cancelled_from = []

    def answer(self, turn):
        self.started.set()
        turn.cancelled.wait(20)

    def cancel(self, turn):
        self.cancelled_from.append(turn.turn_id)


class Asking(Handler):
    """Asks the person one question, then says what came back."""

    def __init__(self, options=("Allow", "Deny"), timeout=None):
        self.options = list(options)
        self.timeout = timeout
        self.asked = threading.Event()
        self.got = []

    def answer(self, turn):
        self.asked.set()
        got = turn.ask("Delete 3 old installers?", self.options, request_id="del", timeout=self.timeout)
        self.got.append(got)
        turn.emit("answer: %s" % got)


class Forgetting(Handler):
    """Asks Keep/Erase about the person's sister's name, and on Erase asks the desktop to erase it."""

    def __init__(self):
        self.replies = []

    def answer(self, turn):
        turn.emit("Your sister is Priya.")
        # The question quotes, verbatim, what it will ask the desktop to erase.
        got = turn.ask("Forget your sister's name, \"Priya\", and the \u201cCaf\u00e9\u201d?", ["Keep", "Erase"],
                       request_id="forget", timeout=5)
        if got == "Erase":
            self.replies.append(turn.redact("forget", ["Priya", "Cafe\u0301"]))
            self.replies.append(turn.redact("forget", ["Priya"]))
        turn.emit(" ok")


class OverReaching(Forgetting):
    """Asks to forget one thing, and on Erase asks the desktop to erase something it never quoted."""

    def answer(self, turn):
        got = turn.ask("Forget the \"temp draft\"?", ["Keep", "Erase"], request_id="forget", timeout=5)
        if got == "Erase":
            self.replies.append(turn.redact("forget", ["temp draft", "don't touch ~/Photos"]))
        turn.emit(" ok")


class Resettable(Handler):
    def __init__(self):
        self.resets = 0

    def answer(self, turn):
        turn.emit("ok")

    def reset(self):
        self.resets += 1


@unittest.skipUnless(support.HAS_UNIX_SOCKETS, "the harness socket is a unix socket")
class PiLeaseTests(unittest.TestCase):
    def setUp(self):
        self.h = Harness("pi", "Pi", Echo(), log=lambda _: None)
        self.h.session = "old"
        self.h._leases = True

    def test_event_in_the_gap_keeps_the_turn_and_only_flushes_observations(self):
        for first in ("thinking", "tool_start", "request", "heartbeat", "close"):
            with self.subTest(first=first):
                self.h.session = "old"
                t = yantrik_harness.Turn(self.h, "old", 7, "private", agent_token="agent")
                t.lease = {"proof": "old-proof", "generation": 1, "agent_token": "agent"}
                self.h._open[7] = t

                def lost(method, params):
                    if first == "heartbeat":
                        raise yantrik_harness.HarnessError("no socket", gone=True)
                    raise yantrik_harness.HarnessError("this session is not attached any more")

                self.h._call = lost
                if first == "thinking":
                    self.assertTrue(t.thinking("wait"))
                if first == "heartbeat":
                    self.h._chunk(t, "")
                if first == "request":
                    self.assertIsNone(t.ask("allow?", timeout=0))
                if first == "close":
                    self.h._close(t)
                else:
                    t.tool_start("one", "search", trail=False)
                    t.emit("held")
                    t.status("stale")
                    self.assertIsNone(t.ask("allow?", timeout=0))
                    t.usage(input_tokens=12)
                    self.h._close(t)
                self.assertTrue(t.away)
                self.assertFalse(t.dropped)
                self.h._asked_resume = self.h._resume_list()
                self.assertEqual(self.h._asked_resume[0]["lease"]["proof"], "old-proof")
                calls = []
                self.h._call = lambda method, params: calls.append((method, params))
                self.h.session = "new"
                self.h._resumed({"resumed": [{"was": 7, "turn_id": 7, "generation": 2, "proof": "fresh"}]})
                self.assertFalse(self.h._open)
                self.assertTrue(t.closed)
                expected = [] if first == "close" else ["tool_start", "held", "usage"]
                self.assertEqual([q.get("delta") or q.get("event", {}).get("kind") or m
                                  for m, q in calls], expected + [yantrik_harness.COMPLETE])
                for _, params in calls:
                    self.assertEqual(params["lease"]["proof"], "fresh")
                    self.assertEqual(params["session"], "new")

    def test_an_ignored_restart_mark_never_appends_the_second_draft(self):
        t = yantrik_harness.Turn(self.h, "old", 7, "private", agent_token="agent")
        t.lease = {"proof": "old-proof", "generation": 1, "agent_token": "agent"}
        self.h._open[7] = t
        t.away = True
        t.restart_reply()
        t.emit("second draft")
        self.h._close(t)
        calls = []

        def call(method, params):
            calls.append((method, params))
            return {"ignored": "unknown event"}

        self.h._call = call
        self.h._asked_resume = self.h._resume_list()
        self.h.session = "new"
        self.h._resumed({"resumed": [{"was": 7, "turn_id": 7, "generation": 2, "proof": "fresh"}]})
        self.assertEqual([m for m, _ in calls], [yantrik_harness.EVENT, yantrik_harness.FAIL])
        self.assertIn("Check what finished", calls[-1][1]["error"])

    def test_guard_never_buffers_or_accepts_a_stale_generation(self):
        t = yantrik_harness.Turn(self.h, "new", 7, "private", agent_token="agent")
        t.lease = {"proof": "fresh", "generation": 2, "agent_token": "agent"}
        calls = []

        def record(params):
            calls.append(params)
            return {"recorded": "tool_guard", "generation": len(calls)}

        self.h._guard_call = record
        self.assertFalse(t.guard("tool_guard"))
        self.assertTrue(t.guard("tool_guard"))
        self.assertEqual(calls[0]["lease"], t.lease)
        self.assertNotIn("private", str(calls))
        t.away = True
        self.assertFalse(t.guard("tool_guard"))
        self.assertEqual(len(calls), 2)

    def test_lost_claim_looks_up_and_closes_once_without_a_second_dispatch(self):
        calls = []

        def call(method, params):
            calls.append((method, params))
            if "claim" in params:
                raise yantrik_harness.HarnessError("lost")
            return {"claimed": 7, "generation": 1}

        self.h._call = call
        self.assertEqual(self.h._claim({"turn_id": 7, "offer": "opaque"}), {})
        self.assertEqual([k for k, _ in calls], [yantrik_harness.POLL, yantrik_harness.POLL, yantrik_harness.FAIL])
        self.assertEqual(calls[0][1]["claim"], calls[1][1]["claim_status"])
        self.assertEqual(calls[2][1]["lease"]["proof"], calls[0][1]["claim"]["proof"])

    def test_reconnect_only_flushes_held_text_under_the_successor(self):
        for accepted in [True, False]:
            with self.subTest(accepted=accepted):
                t = yantrik_harness.Turn(self.h, "old", 7, "private", agent_token="agent")
                t.lease = {"proof": "old-proof", "generation": 1, "agent_token": "agent"}
                t.away = True
                self.h._open[7] = t
                calls = []
                self.h._call = lambda method, params: calls.append((method, params))
                t.emit("held")
                self.h._close(t)
                self.h._asked_resume = self.h._resume_list()
                self.assertNotIn("prompt", self.h._asked_resume[0])
                self.h.session = "new"
                grant = {"was": 7, "turn_id": 7, "generation": 2, "proof": "fresh"}
                self.h._resumed({"resumed": [grant] if accepted else []})
                self.assertEqual(t.dropped, not accepted)
                self.assertFalse(self.h._open)
                self.assertEqual([m for m, _ in calls], [yantrik_harness.CHUNK, yantrik_harness.COMPLETE] if accepted else [])
                for _, body in calls:
                    self.assertEqual(body["session"], "new")
                    self.assertEqual(body["lease"]["proof"], "fresh")


class HarnessTests(unittest.TestCase):
    def setUp(self):
        self.desktop = FakeDesktop()
        self.addCleanup(self.desktop.stop)

    def start(self, handler, **kwargs):
        kwargs.setdefault("heartbeat_seconds", 30.0)
        kwargs.setdefault("poll_interval", 0.02)
        kwargs.setdefault("retry_seconds", 0.2)
        harness = Harness("test", "Test", handler, detail="a fake", tools=True,
                          address=self.desktop.path, log=lambda message: None, **kwargs)
        thread = threading.Thread(target=harness.run, daemon=True)
        thread.start()
        self.addCleanup(thread.join, 3)
        self.addCleanup(harness.stop)
        self.assertTrue(wait_for(lambda: bool(self.desktop.attachments)), "never attached")
        return harness

    # ── the happy path ──────────────────────────────────────────────────

    def test_a_turn_goes_out_and_comes_back_in_pieces(self):
        self.start(Echo())
        announced = self.desktop.attachments[0]
        self.assertEqual(announced["id"], "test")
        self.assertEqual(announced["detail"], "a fake")
        self.assertTrue(announced["tools"])
        self.assertFalse(announced["memory"])
        self.assertNotIn("handover_context", announced)
        self.assertNotIn("needs_model", announced)

        turn = self.desktop.ask("what is open?")
        self.assertEqual(self.desktop.wait_closed(turn)[1], "complete")
        self.assertEqual(self.desktop.text(turn), "You said: what is open?")

    def test_a_mind_says_that_it_marks_what_it_recalls_only_when_it_does(self):
        self.start(Echo())
        self.assertNotIn("marks_recall", self.desktop.attachments[0])
        self.desktop.attachments.clear()
        self.start(Echo(), marks_recall=True)
        self.assertIs(self.desktop.attachments[0].get("marks_recall"), True)

    def test_only_yantrik_mind_says_that_it_has_no_shell_of_its_own(self):
        self.start(Echo())
        self.assertNotIn("no_shell_of_its_own", self.desktop.attachments[0], "left out, it means that there is one")
        saying = sorted(str(p.relative_to(support.HARNESSES)) for p in support.HARNESSES.rglob("*.py")
                        if "tests" not in p.parts and p.name != "yantrik_harness.py" and "no_shell_of_its_own" in p.read_text("utf-8"))
        self.assertEqual(saying, [os.path.join("mind", "yantrik_mind.py")])

    def test_a_mind_with_no_shell_says_so(self):
        self.start(Echo(), no_shell_of_its_own=True)
        self.assertIs(self.desktop.attachments[0].get("no_shell_of_its_own"), True)

    def test_a_mind_without_a_model_says_so_as_it_attaches(self):
        for none, said in ((True, True), (False, None)):
            self.desktop.attachments.clear()
            self.start(Echo(), needs_model=lambda: none)
            self.assertIs(self.desktop.attachments[0].get("needs_model"), said)

    def test_the_context_the_desktop_offers_reaches_the_handler(self):
        seen = []

        class Peek(Handler):
            def answer(self, turn):
                seen.append(turn.context)
                turn.emit("ok")

        self.start(Peek())
        turn = self.desktop.ask("where am I?", context='{"machine": {"timezone": "Asia/Kolkata"}}')
        self.desktop.wait_closed(turn)
        self.assertIn("Asia/Kolkata", seen[0])

    def test_the_persons_picks_reach_the_handler_and_a_turn_without_them_reads_as_none(self):
        seen = []

        class Peek(Handler):
            def answer(self, turn):
                seen.append((turn.model, turn.effort, turn.attachments))
                turn.emit("ok")

        self.start(Peek())
        picked = {"model": "free-groq/openai/gpt-oss-120b", "effort": "high",
                  "attachments": [{"name": "a.txt", "path": "/tmp/a.txt", "size": 1, "sha256": "00",
                                   "handed_over_by": "person", "via": "lens", "at": "now"}]}
        turn = self.desktop.ask("look", options=picked)
        self.desktop.wait_closed(turn)
        turn = self.desktop.ask("again")
        self.desktop.wait_closed(turn)
        turn = self.desktop.ask("odd", options={"effort": "turbo", "attachments": "nope"})
        self.desktop.wait_closed(turn)
        self.assertEqual(seen[0][0], "free-groq/openai/gpt-oss-120b")
        self.assertEqual(seen[0][1], "high")
        self.assertEqual(seen[0][2][0]["handed_over_by"], "person")
        self.assertEqual(seen[1], ("", "", []), "an older desktop's turn chose nothing")
        self.assertEqual(seen[2], ("", "", []), "what is not understood is ignored")

    # ── closed exactly once ─────────────────────────────────────────────

    def test_a_handler_that_raises_fails_the_turn_once_with_a_readable_sentence(self):
        self.start(Raising())
        turn = self.desktop.ask("hi")
        closed = self.desktop.wait_closed(turn)
        self.assertEqual(closed[1], "fail")
        self.assertEqual(closed[2], "my model is not loaded.")
        time.sleep(0.2)
        self.assertEqual(len(self.desktop.closes_for(turn)), 1, "closed twice")

    def test_a_handler_that_raises_after_a_tool_trail_still_fails_the_turn(self):
        self.start(SaysThenRaises())
        turn = self.desktop.ask("hi")
        closed = self.desktop.wait_closed(turn)
        self.assertEqual((closed[1], closed[2]), ("fail", "the account refused this."))
        self.assertIn("os_act", self.desktop.text(turn), "what was said stays")

    def test_a_handler_that_says_nothing_says_so_rather_than_leaving_an_empty_bubble(self):
        self.start(Silent())
        turn = self.desktop.ask("hi")
        self.assertEqual(self.desktop.wait_closed(turn)[1], "complete")
        self.assertEqual(self.desktop.text(turn), "(no answer)")
        self.assertEqual(len(self.desktop.closes_for(turn)), 1)

    def test_stop_cancels_the_running_turn_and_both_turns_are_closed_once(self):
        handler = Waiting()
        self.start(handler)
        working = self.desktop.ask("a long job")
        self.assertTrue(handler.started.wait(3), "the turn never started")
        stopping = self.desktop.ask("/stop")

        self.assertEqual(self.desktop.wait_closed(stopping)[1], "complete")
        self.assertIn("stopping", self.desktop.text(stopping))
        self.assertEqual(self.desktop.wait_closed(working)[1], "complete")
        self.assertEqual(self.desktop.text(working), "(stopped)")
        self.assertEqual(handler.cancelled_from, [working])
        time.sleep(0.2)
        self.assertEqual(len(self.desktop.closes_for(working)), 1)
        self.assertEqual(len(self.desktop.closes_for(stopping)), 1)

    def test_new_is_answered_here_and_reaches_the_handler(self):
        handler = Resettable()
        self.start(handler)
        turn = self.desktop.ask("/new")
        self.assertEqual(self.desktop.wait_closed(turn)[1], "complete")
        self.assertEqual(handler.resets, 1)
        self.assertIn("new conversation", self.desktop.text(turn))

    def test_a_new_that_did_not_work_ends_as_a_failure(self):
        # The desktop takes any other end for "forgotten", and lets go of what the old chat had read (#2128).
        class Stuck(Resettable):
            def reset(self):
                raise RuntimeError("the session store is locked")

        self.start(Stuck())
        turn = self.desktop.ask("/new")
        closed = self.desktop.wait_closed(turn)
        self.assertNotEqual(closed[1], "complete")
        self.assertIn("could not start a new conversation", json.dumps(closed, default=str))

    # ── staying alive ───────────────────────────────────────────────────

    def test_a_slow_turn_keeps_breathing(self):
        # Without this the desktop reaps the harness after 90 seconds and tells the person it
        # stopped responding while it is working.
        handler = Slow(seconds=1.0)
        self.start(handler, heartbeat_seconds=0.2)
        turn = self.desktop.ask("something slow")
        self.assertTrue(wait_for(lambda: self.desktop.heartbeats(turn) >= 2, timeout=3),
                        "no heartbeat during a slow turn")
        handler.release.set()
        self.desktop.wait_closed(turn)
        self.assertEqual(self.desktop.text(turn), "done")

    def test_a_dead_session_is_recovered_by_attaching_again(self):
        self.start(Echo())
        self.desktop.invalidate()
        self.assertTrue(wait_for(lambda: len(self.desktop.attachments) >= 2, timeout=5),
                        "never re-attached")
        turn = self.desktop.ask("still there?")
        self.assertEqual(self.desktop.wait_closed(turn)[1], "complete")
        self.assertEqual(self.desktop.text(turn), "You said: still there?")

    # ── a message that arrives while you are working ────────────────────

    def test_a_second_turn_mid_turn_is_answered_rather_than_queued(self):
        handler = Slow(seconds=5.0)
        self.start(handler)
        first = self.desktop.ask("the long one")
        self.assertTrue(handler.started.wait(3))
        second = self.desktop.ask("and this?")

        self.assertEqual(self.desktop.wait_closed(second)[1], "complete")
        self.assertIn("still working", self.desktop.text(second))
        self.assertIn("/stop", self.desktop.text(second))
        handler.release.set()
        self.desktop.wait_closed(first)

    def test_a_concurrent_handler_runs_both_at_once(self):
        class Both(Handler):
            concurrent = True

            def __init__(self):
                self.running = 0
                self.most = 0
                self.lock = threading.Lock()

            def answer(self, turn):
                with self.lock:
                    self.running += 1
                    self.most = max(self.most, self.running)
                time.sleep(0.3)
                with self.lock:
                    self.running -= 1
                turn.emit("ok")

        handler = Both()
        self.start(handler)
        first = self.desktop.ask("one")
        second = self.desktop.ask("two")
        self.desktop.wait_closed(first)
        self.desktop.wait_closed(second)
        self.assertEqual(handler.most, 2)
        self.assertEqual(self.desktop.text(second), "ok")


class TrailTests(unittest.TestCase):
    def test_a_tool_call_is_one_line_naming_what_it_touched(self):
        self.assertEqual(tool_trail("os_act", {"app": "calendar", "action": "add_event"}),
                         "⚙️ os_act calendar.add_event")
        self.assertEqual(tool_trail("os_describe", {"app": "notes"}), "⚙️ os_describe notes")
        self.assertEqual(tool_trail("os_apps", {}), "⚙️ os_apps")
        # A model that copies `new_note()` out of os_describe sends the punctuation too.
        self.assertEqual(tool_trail("os_act", {"app": "notes", "action": "new_note()"}),
                         "⚙️ os_act notes.new_note")

    def test_the_arguments_ride_on_the_line_so_the_panel_can_show_them(self):
        # #125: the panel showed `os_act studio.generate` and nothing of what was generated,
        # next to an approval card that listed every argument of the same call.
        line = tool_trail("os_act", {"app": "studio", "action": "generate",
                                     "args": {"prompt": "a red kite", "count": 1}})
        self.assertEqual(line, '⚙️ os_act studio.generate {"args":{"prompt":"a red kite","count":1}}')
        # What the label already says is not said twice.
        self.assertNotIn('"app"', line)

    def test_the_trail_is_one_line_whatever_the_arguments_hold(self):
        line = tool_trail("os_act", {"app": "notes", "action": "new_note",
                                     "args": {"body": "first line\nsecond line", "when": object()}})
        self.assertEqual(len(line.splitlines()), 1)
        self.assertIn("first line\\nsecond line", line)

    def test_the_trail_sits_on_its_own_line_with_a_blank_one_after_it(self):
        turn, recorder = recording_turn("hi")
        turn.emit("Looking at the calendar.")
        turn.tool("os_act", {"app": "calendar", "action": "add_event"})
        turn.emit("Done.")
        self.assertEqual(
            said(recorder),
            "Looking at the calendar.\n⚙️ os_act calendar.add_event\n\nDone.")

    def test_a_trail_first_does_not_start_with_a_stray_newline(self):
        turn, recorder = recording_turn("hi")
        turn.tool("os_apps", {})
        self.assertEqual(said(recorder), "⚙️ os_apps\n\n")


class EventTests(unittest.TestCase):
    """What a turn says it is doing, beside the text."""

    # Wire contract in crates/yantrik-harness/src/protocol.rs, independent of the chunk size.
    MAX_EVENT_BYTES = 64 * 1024

    def test_a_tool_call_is_a_card_and_still_a_trail_line(self):
        turn, recorder = recording_turn("add dentist")
        turn.tool_start("t1", "os_act", args={"app": "calendar", "action": "add_event"})
        turn.tool_output("t1", "added\n")
        turn.tool_end("t1", True, "added the event\nsecond line", exit_code=0)
        self.assertEqual(recorder.kinds(), ["tool_start", "tool_output", "tool_end"])
        start, output, end = recorder.events
        self.assertEqual((start["call"], start["name"], start["target"]),
                         ("t1", "os_act", "calendar.add_event"))
        self.assertEqual(start["args"], {"app": "calendar", "action": "add_event"})
        self.assertEqual((output["stream"], output["delta"]), ("stdout", "added\n"))
        self.assertEqual((end["ok"], end["summary"], end["exit_code"]),
                         (True, "added the event", 0))
        # Every reader of the text — and every panel that draws no cards — still sees the call.
        self.assertEqual(said(recorder), tool_trail("os_act", {"app": "calendar",
                                                               "action": "add_event"}) + "\n\n")

    def test_the_trail_line_can_be_left_out_for_a_call_that_touched_nothing(self):
        turn, recorder = recording_turn("hi")
        turn.tool_start("t1", "os_act", args={"arguments": "{not json"}, trail=False)
        self.assertEqual(said(recorder), "")
        self.assertEqual(recorder.kinds(), ["tool_start"])

    def test_long_output_is_sent_in_pieces_each_under_the_desktops_limit(self):
        import json
        turn, recorder = recording_turn("hi")
        # ASCII, and characters that the wire escapes to twelve bytes each.
        for text in ("x" * 200_000, "\U0001F600" * 30_000):
            recorder.events.clear()
            turn.tool_output("t1", text)
            self.assertGreater(len(recorder.events), 1)
            self.assertEqual("".join(e["delta"] for e in recorder.events), text)
            for event in recorder.events:
                self.assertLess(len(json.dumps(event)), self.MAX_EVENT_BYTES)

    def test_huge_arguments_are_cut_rather_than_the_call_refused(self):
        import json
        turn, recorder = recording_turn("hi")
        turn.tool_start("t1", "os_act", args={"app": "notes", "body": "y" * 100_000}, trail=False)
        event = recorder.events[0]
        self.assertLess(len(json.dumps(event)), self.MAX_EVENT_BYTES)
        self.assertTrue(event["args"]["truncated"])
        self.assertEqual(event["target"], "notes")

    def test_thinking_status_and_usage(self):
        turn, recorder = recording_turn("hi")
        turn.thinking("let me look")
        turn.status("waiting for your approval")
        turn.usage(model="qwen", output_tokens=412)
        self.assertEqual(recorder.events, [
            {"kind": "thinking", "delta": "let me look"},
            {"kind": "status", "text": "waiting for your approval"},
            # What the harness does not know is left out, not sent as zero.
            {"kind": "usage", "model": "qwen", "output_tokens": 412},
        ])

    def test_a_target_is_what_was_touched_when_that_can_be_said(self):
        self.assertEqual(yantrik_harness.tool_target("os_act", {"app": "notes", "action": "new_note()"}),
                         "notes.new_note")
        self.assertEqual(yantrik_harness.tool_target("read", {"path": "~/Pictures"}), "~/Pictures")
        self.assertEqual(yantrik_harness.tool_target("bash", {"command": "ls -la\npwd"}), "ls -la")
        self.assertEqual(yantrik_harness.tool_target("os_apps", {}), "")

    def test_a_turn_knows_its_conversation_and_its_agent(self):
        turn, _ = recording_turn("hi", conversation="c-7f3a91", agent_token="ab" * 16)
        self.assertEqual((turn.conversation, turn.agent_token), ("c-7f3a91", "ab" * 16))
        plain, _ = recording_turn("hi")
        self.assertEqual((plain.conversation, plain.agent_token), ("main", ""))


class Minds(Handler):
    """One `Mind` per conversation, recorded, for the PerConversation tests."""

    def __init__(self):
        self.made = []          # (conversation, token)
        self.closed = []        # conversations whose mind was closed
        self.lock = threading.Lock()

    def make(self, conversation, token):
        outer = self

        class Mind(Handler):
            def __init__(self):
                self.conversation = conversation
                self.resets = 0
                self.running = threading.Event()
                self.release = threading.Event()

            def answer(self, turn):
                self.running.set()
                if turn.text == "slow":
                    self.release.wait(20)
                turn.emit("%s heard %s" % (conversation, turn.text))

            def reset(self):
                self.resets += 1

            def close(self):
                with outer.lock:
                    outer.closed.append(conversation)

        with self.lock:
            self.made.append((conversation, token))
        return Mind()


@unittest.skipUnless(support.HAS_UNIX_SOCKETS, "the harness socket is a unix socket")
class ConversationTests(unittest.TestCase):
    def setUp(self):
        self.desktop = FakeDesktop()
        self.addCleanup(self.desktop.stop)
        self.logged = []

    def start(self, handler, desktop=None):
        desktop = desktop or self.desktop
        harness = Harness("test", "Test", handler, address=desktop.path,
                          log=self.logged.append, heartbeat_seconds=30.0,
                          poll_interval=0.02, retry_seconds=0.2)
        thread = threading.Thread(target=harness.run, daemon=True)
        thread.start()
        self.addCleanup(thread.join, 3)
        self.addCleanup(harness.stop)
        self.assertTrue(wait_for(lambda: bool(desktop.attachments)), "never attached")
        return harness

    def test_a_harness_says_whether_it_holds_many_conversations(self):
        self.start(yantrik_harness.PerConversation(Minds().make))
        self.assertTrue(self.desktop.attachments[0]["conversations"])
        other = FakeDesktop()
        self.addCleanup(other.stop)
        self.start(Echo(), desktop=other)
        self.assertFalse(other.attachments[0]["conversations"])

    def test_each_conversation_gets_its_own_mind_made_with_its_agents_token(self):
        minds = Minds()
        self.start(yantrik_harness.PerConversation(minds.make))
        a = self.desktop.ask("hi", conversation="c-aaaaaa", agent_token="a" * 32)
        b = self.desktop.ask("hi", conversation="c-bbbbbb", agent_token="b" * 32)
        # The second message to c-aaaaaa goes only once the first has closed: sent while it is
        # still running, it is rightly answered "still working", which is a different test.
        self.desktop.wait_closed(a)
        again = self.desktop.ask("again", conversation="c-aaaaaa", agent_token="a" * 32)
        for turn in (b, again):
            self.desktop.wait_closed(turn)
        self.assertEqual(self.desktop.text(a), "c-aaaaaa heard hi")
        self.assertEqual(self.desktop.text(b), "c-bbbbbb heard hi")
        self.assertEqual(self.desktop.text(again), "c-aaaaaa heard again")
        self.assertEqual(sorted(minds.made), [("c-aaaaaa", "a" * 32), ("c-bbbbbb", "b" * 32)])

    def test_different_conversations_run_at_once_and_the_same_one_does_not(self):
        minds = Minds()
        handler = yantrik_harness.PerConversation(minds.make)
        self.start(handler)
        slow = self.desktop.ask("slow", conversation="c-aaaaaa")
        self.assertTrue(wait_for(lambda: handler.mind("c-aaaaaa") is not None
                                 and handler.mind("c-aaaaaa").running.is_set()))
        # Another conversation is answered while the first is still working...
        other = self.desktop.ask("quick", conversation="c-bbbbbb")
        self.assertEqual(self.desktop.wait_closed(other)[1], "complete")
        self.assertEqual(self.desktop.text(other), "c-bbbbbb heard quick")
        # ...and a second message to the busy one is told so, not interleaved into it.
        same = self.desktop.ask("and this?", conversation="c-aaaaaa")
        self.desktop.wait_closed(same)
        self.assertIn("still working", self.desktop.text(same))
        self.assertEqual(self.desktop.closes_for(slow), [])
        handler.mind("c-aaaaaa").release.set()
        self.assertEqual(self.desktop.wait_closed(slow)[1], "complete")

    def test_stop_in_one_conversation_leaves_the_others_running(self):
        handler = Waiting()

        class Two(Handler):
            conversations = True

            def answer(self, turn):
                handler.answer(turn)

            def cancel(self, turn):
                handler.cancel(turn)

        self.start(Two())
        one = self.desktop.ask("job", conversation="c-111111")
        self.assertTrue(handler.started.wait(3))
        two = self.desktop.ask("job", conversation="c-222222")
        self.assertTrue(wait_for(lambda: len(self.desktop.open_turns) == 2))
        stop = self.desktop.ask("/stop", conversation="c-111111")
        self.desktop.wait_closed(stop)
        self.desktop.wait_closed(one)
        self.assertEqual(handler.cancelled_from, [one])
        self.assertEqual(self.desktop.closes_for(two), [], "stopped a conversation nobody stopped")

    def test_new_forgets_only_its_own_conversation(self):
        minds = Minds()
        handler = yantrik_harness.PerConversation(minds.make)
        self.start(handler)
        for conversation in ("c-aaaaaa", "c-bbbbbb"):
            self.desktop.wait_closed(self.desktop.ask("hi", conversation=conversation))
        self.desktop.wait_closed(self.desktop.ask("/new", conversation="c-aaaaaa"))
        self.assertEqual(handler.mind("c-aaaaaa").resets, 1)
        self.assertEqual(handler.mind("c-bbbbbb").resets, 0)

    # ── questions (#25) ─────────────────────────────────────────────────

    def test_a_question_waits_for_the_persons_answer_and_gets_it_once(self):
        handler = Asking()
        self.start(handler)
        turn = self.desktop.ask("clean up Downloads")
        self.assertTrue(wait_for(lambda: (turn, "del") in self.desktop.questions), "the question was not asked")
        asked = self.desktop.questions[(turn, "del")]
        self.assertEqual((asked["prompt"], asked["options"]), ("Delete 3 old installers?", ["Allow", "Deny"]))
        time.sleep(0.3)
        self.assertEqual(handler.got, [], "it answered before the person did")
        self.assertTrue(self.desktop.answer(turn, "del", "Allow"))
        self.assertFalse(self.desktop.answer(turn, "del", "Deny"), "a second answer is refused")
        self.desktop.wait_closed(turn)
        self.assertEqual(handler.got, ["Allow"])
        self.assertEqual(self.desktop.text(turn), "answer: Allow")

    def test_redact_sends_digests_never_the_words_and_returns_the_desktops_reply(self):
        handler = Forgetting()
        self.start(handler)
        turn = self.desktop.ask("forget my sister's name")
        self.assertTrue(wait_for(lambda: (turn, "forget") in self.desktop.questions))
        self.assertTrue(self.desktop.answer(turn, "forget", "Erase"))
        self.desktop.wait_closed(turn)
        self.assertEqual(handler.replies[0], {"redacted": 2, "where": ["transcript", "runs"]})
        self.assertIn("refused", handler.replies[1], "once per question")
        sent = json.dumps(self.desktop.redactions)
        self.assertNotIn("Priya", sent)
        self.assertNotIn("Caf", sent)
        needles = self.desktop.redactions[0][1]["needles"]
        self.assertEqual(needles[0], yantrik_harness.needle("Priya"))
        self.assertEqual(needles[0]["len"], 5)
        # Composed and decomposed are one needle: NFC before hashing, length after it.
        self.assertEqual(needles[1], yantrik_harness.needle("Caf\u00e9"))
        self.assertEqual(needles[1]["len"], 4)

    def test_a_redact_of_words_the_question_never_quoted_is_refused(self):
        handler = OverReaching()
        self.start(handler)
        turn = self.desktop.ask("tidy up")
        self.assertTrue(wait_for(lambda: (turn, "forget") in self.desktop.questions))
        self.assertTrue(self.desktop.answer(turn, "forget", "Erase"))
        self.desktop.wait_closed(turn)
        self.assertEqual(handler.replies, [{"refused": "a needle is not in the question the person answered"}])

    def test_a_keep_answer_sends_no_redact(self):
        handler = Forgetting()
        self.start(handler)
        turn = self.desktop.ask("forget my sister's name")
        self.assertTrue(wait_for(lambda: (turn, "forget") in self.desktop.questions))
        self.desktop.answer(turn, "forget", "Keep")
        self.desktop.wait_closed(turn)
        self.assertEqual((handler.replies, self.desktop.redactions), ([], []))

    def test_needles_match_the_shared_fixtures(self):
        # The same file the desktop's Rust tests assert (crates/yantrik-harness/src/redact.rs):
        # both sides compute exactly these digests and lengths.
        path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures", "redact_needles.json")
        with open(path, encoding="utf-8") as f:
            fixtures = json.load(f)
        self.assertEqual([f["text"] for f in fixtures],
                         ["Straße", "İstanbul", "É", "É", "throwaway-erase2"])
        for f in fixtures:
            self.assertEqual(yantrik_harness.needle(f["text"]), {"sha256": f["sha256"], "len": f["len"]},
                             repr(f["text"]))

    def test_quoted_spans_match_the_shared_fixtures(self):
        # The same file the desktop's Rust tests assert (crates/yantrik-harness/src/redact.rs).
        path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures", "redact_spans.json")
        with open(path, encoding="utf-8") as f:
            fixtures = json.load(f)
        self.assertGreaterEqual(len(fixtures), 9)
        for f in fixtures:
            spans = yantrik_harness.quoted_spans(f["question"])
            self.assertEqual(spans, f["spans"], f["case"])
            self.assertEqual([s for s in spans if len(s) < yantrik_harness.REDACT_MIN_CHARS], f["too_short"], f["case"])

    def test_a_needle_is_the_same_in_every_case_and_counted_after_lowercasing(self):
        n = yantrik_harness.needle("throwaway-erase2")
        self.assertEqual(yantrik_harness.needle("THROWAWAY-ERASE2"), n)
        self.assertEqual(yantrik_harness.needle("Throwaway-Erase2"), n)
        self.assertEqual(yantrik_harness.needle("CAFÉ"), yantrik_harness.needle("café"))
        self.assertEqual(yantrik_harness.needle("İstanbul")["len"], 9)

    def test_redact_checks_its_needles_before_sending(self):
        turn = yantrik_harness.Turn.__new__(yantrik_harness.Turn)
        turn.harness = None
        self.assertIn("unsent", yantrik_harness.Turn.redact(turn, "r", []))
        self.assertIn("unsent", yantrik_harness.Turn.redact(turn, "r", ["x"] * 17))
        self.assertIn("unsent", yantrik_harness.Turn.redact(turn, "r", ["x" * 4097]))
        # "e" or "not" would erase too much: not sent.
        self.assertEqual(yantrik_harness.Turn.redact(turn, "r", ["e"]), {"unsent": "a needle is too short to erase safely"})
        self.assertIn("unsent", yantrik_harness.Turn.redact(turn, "r", ["not"]))
        # A lone surrogate cannot be hashed as UTF-8: not sent, not an exception.
        self.assertIn("unsent", yantrik_harness.Turn.redact(turn, "r", ["Priya" + chr(0xD800)]))

    def test_a_desktop_that_cannot_take_a_question_gets_none_at_once(self):
        self.desktop.keeps_runs = False
        handler = Asking()
        self.start(handler)
        turn = self.desktop.ask("clean up Downloads")
        self.desktop.wait_closed(turn)
        self.assertEqual(handler.got, [None])

    def test_a_desktop_from_before_events_gets_none_at_once(self):
        old = FakeDesktop(events=False)
        self.addCleanup(old.stop)
        handler = Asking()
        self.start(handler, desktop=old)
        turn = old.ask("clean up Downloads")
        old.wait_closed(turn)
        self.assertEqual(handler.got, [None])

    def test_stopping_the_turn_ends_the_wait(self):
        handler = Asking()
        self.start(handler)
        turn = self.desktop.ask("clean up Downloads")
        self.assertTrue(wait_for(lambda: (turn, "del") in self.desktop.questions))
        self.desktop.stop_agent(turn_id=turn)
        self.desktop.wait_closed(turn)
        self.assertEqual(handler.got, [None])

    def test_a_question_left_unanswered_gives_up_at_its_timeout(self):
        handler = Asking(timeout=0.5)
        self.start(handler)
        turn = self.desktop.ask("clean up Downloads")
        self.desktop.wait_closed(turn)
        self.assertEqual(handler.got, [None])

    def test_a_cancelled_turn_is_stopped_and_still_closed_once(self):
        handler = Waiting()
        self.start(handler)
        turn = self.desktop.ask("a long job")
        self.assertTrue(handler.started.wait(3))
        self.desktop.stop_agent(turn_id=turn)
        self.assertTrue(wait_for(lambda: handler.cancelled_from == [turn]), "the mind was not told")
        self.desktop.wait_closed(turn)
        time.sleep(0.2)
        self.assertEqual(len(self.desktop.closes_for(turn)), 1)

    def test_a_stop_word_behind_the_desktops_own_stop_does_not_say_nothing_was_running(self):
        handler = Waiting()
        self.start(handler)
        turn = self.desktop.ask("a long job")
        self.assertTrue(handler.started.wait(3))
        self.desktop.stop_agent(turn_id=turn)
        self.desktop.wait_closed(turn)
        stop = self.desktop.ask("/stop")
        self.desktop.wait_closed(stop)
        self.assertEqual(self.desktop.text(stop), "stopped.")

    def test_a_stop_with_nothing_running_says_so(self):
        self.start(Waiting())
        stop = self.desktop.ask("/stop")
        self.desktop.wait_closed(stop)
        self.assertEqual(self.desktop.text(stop), "nothing was running.")

    def test_an_ended_conversation_lets_its_mind_go(self):
        minds = Minds()
        handler = yantrik_harness.PerConversation(minds.make)
        self.start(handler)
        self.desktop.wait_closed(self.desktop.ask("hi", conversation="c-aaaaaa"))
        self.desktop.wait_closed(self.desktop.ask("hi", conversation="c-bbbbbb"))
        self.desktop.stop_agent(conversation="c-aaaaaa")
        self.assertTrue(wait_for(lambda: minds.closed == ["c-aaaaaa"]), minds.closed)
        self.assertEqual(handler.held(), ["c-bbbbbb"])

    def test_a_conversation_started_over_under_a_new_token_gets_a_new_mind(self):
        # The desktop stopped `main` and the Lens spoke to it again: the same conversation name,
        # a new agent. A process made under the old token must not answer for the new one.
        minds = Minds()
        self.start(yantrik_harness.PerConversation(minds.make))
        self.desktop.wait_closed(self.desktop.ask("hi", conversation="main", agent_token="a" * 32))
        self.desktop.wait_closed(self.desktop.ask("hi", conversation="main", agent_token="b" * 32))
        self.assertEqual(minds.made, [("main", "a" * 32), ("main", "b" * 32)])
        self.assertTrue(wait_for(lambda: minds.closed == ["main"]))

    def test_a_turn_open_across_a_shell_restart_is_finished_on_the_desktop_that_came_back(self):
        # #246: the shell restarted mid-answer. The mind kept working; what it said while there
        # was no desktop is held, the harness attaches again saying what it still holds, and
        # the rest of the answer lands on the turn the new desktop gave back. The mind is not
        # stopped and not made again: the same conversation goes on under the same token.
        minds = Minds()
        handler = yantrik_harness.PerConversation(minds.make)
        self.start(handler)
        turn = self.desktop.ask("slow", conversation="main", agent_token="a" * 32)
        self.assertTrue(wait_for(lambda: handler.mind("main") is not None
                                 and handler.mind("main").running.is_set()))
        self.desktop.restart()
        handler.mind("main").release.set()
        self.assertTrue(wait_for(lambda: turn in self.desktop.resumed, timeout=5),
                        self.desktop.attachments[-1])
        again = self.desktop.resumed[turn]
        self.assertEqual(self.desktop.attachments[-1]["resume"],
                         [{"conversation": "main", "agent_token": "a" * 32,
                           "turn_id": turn, "prompt": "slow"}])
        closed = self.desktop.wait_closed(again)
        self.assertEqual(closed[1], "complete", closed)
        self.assertEqual(self.desktop.text(again), "main heard slow")
        self.assertEqual(minds.made, [("main", "a" * 32)], "the same mind, not a new one")
        self.assertEqual(minds.closed, [], "and not stopped")

    def test_attaching_again_ends_the_conversations_of_the_session_before(self):
        minds = Minds()
        handler = yantrik_harness.PerConversation(minds.make)
        self.start(handler)
        self.desktop.wait_closed(self.desktop.ask("hi", conversation="c-aaaaaa"))
        self.desktop.invalidate()
        self.assertTrue(wait_for(lambda: len(self.desktop.attachments) >= 2, timeout=5))
        self.assertTrue(wait_for(lambda: minds.closed == ["c-aaaaaa"]), minds.closed)
        self.assertEqual(handler.held(), [])

    def test_past_its_own_limit_a_new_conversation_is_told_why(self):
        minds = Minds()
        self.start(yantrik_harness.PerConversation(minds.make, limit=1))
        self.desktop.wait_closed(self.desktop.ask("hi", conversation="c-aaaaaa"))
        closed = self.desktop.wait_closed(self.desktop.ask("hi", conversation="c-bbbbbb"))
        self.assertEqual(closed[1], "fail")
        self.assertIn("already holding 1 conversations", closed[2])

    def test_events_reach_the_desktop_for_their_turn(self):
        class Tooling(Handler):
            def answer(self, turn):
                turn.emit("Looking.\n")
                turn.tool_start("t1", "os_apps")
                turn.tool_output("t1", "notes, calendar")
                turn.tool_end("t1", True, "2 apps")
                turn.usage(model="m", input_tokens=10)
                turn.emit("Two apps.")

        self.start(Tooling())
        turn = self.desktop.ask("what is open?")
        self.assertEqual(self.desktop.wait_closed(turn)[1], "complete")
        self.assertEqual(self.desktop.kinds(turn), ["tool_start", "tool_output", "tool_end", "usage"])
        self.assertIn("⚙️ os_apps", self.desktop.text(turn))
        self.assertTrue(self.desktop.text(turn).endswith("Two apps."))

    def test_against_a_desktop_from_before_events_the_turn_is_unchanged(self):
        old = FakeDesktop(events=False)
        self.addCleanup(old.stop)

        class Tooling(Handler):
            def answer(self, turn):
                for n in range(3):
                    turn.tool_start("t%d" % n, "os_apps")
                    turn.tool_end("t%d" % n, True)
                turn.emit("done")

        self.start(Tooling(), desktop=old)
        turn = old.ask("hi")
        self.assertEqual(old.wait_closed(turn)[1], "complete")
        self.assertTrue(old.text(turn).endswith("done"))
        self.assertEqual(old.text(turn).count("⚙️ os_apps"), 3)
        # Said once, not once per event.
        self.assertEqual(sum("does not take harness.event" in m for m in self.logged), 1)


class NoteTests(unittest.TestCase):
    """What the desktop has to tell an agent since its last turn, from the turn's context."""

    def test_notes_are_read_from_the_context_and_nothing_else_is(self):
        import json
        context = json.dumps({"machine": {"timezone": "UTC"},
                              "notes": ["Your command `make` finished: exit code 0.", "  "]})
        turn, _ = recording_turn("what now?", context)
        self.assertEqual(turn.notes, ["Your command `make` finished: exit code 0."])
        self.assertEqual(
            turn.notes_before(turn.text),
            "[From the desktop, since your last turn:\n- Your command `make` finished: exit "
            "code 0.]\n\nwhat now?")
        # No notes, a context that is not an object, and no context at all: the text alone.
        for context in (json.dumps({"machine": {}}), "plain words", None, json.dumps(["x"])):
            turn, _ = recording_turn("hi", context)
            self.assertEqual((turn.notes, turn.notes_before("hi")), ([], "hi"), context)

    def test_whats_going_on_is_in_front_of_the_persons_message(self):
        import json
        note = "What's going on for the person (from their calendar and notes, read by the desktop):\n- Dentist, tomorrow 15:00"
        turn, _ = recording_turn("what am i working on this week?", json.dumps({"machine": {}, "notes": [note]}))
        said = turn.notes_before(turn.text)
        self.assertTrue(said.startswith("[From the desktop, since your last turn:\n- What's going on"), said)
        self.assertIn("  - Dentist, tomorrow 15:00", said)
        self.assertTrue(said.endswith("]\n\nwhat am i working on this week?"), said)

    def test_a_note_of_several_lines_stays_inside_its_bullet(self):
        import json
        turn, _ = recording_turn("go", json.dumps({"notes": ["ended.\nIts last lines:\nok"]}))
        self.assertIn("- ended.\n  Its last lines:\n  ok]", turn.notes_before("go"))

    def test_a_command_tool_is_given_as_long_as_the_command_it_waits_for(self):
        # run_command waits `wait_seconds` for the command on top of everything an os_act can
        # wait for; a client allowing only the flat budget would cut it off.
        self.assertEqual(yantrik_harness.mcp_timeout("os_act", {"app": "x"}), 300.0)
        self.assertEqual(yantrik_harness.mcp_timeout("run_command", {"command": "ls"}), 420.0)
        self.assertEqual(yantrik_harness.mcp_timeout("run_command", {"wait_seconds": 600}), 900.0)
        self.assertEqual(yantrik_harness.mcp_timeout("command_status", {"wait_seconds": 5000}), 900.0)
        self.assertEqual(yantrik_harness.mcp_timeout("command_status", {"wait_seconds": "x"}), 420.0)
        self.assertEqual(yantrik_harness.mcp_timeout("command_kill", {"job": "j"}), 300.0)
        # hand_off waits only when told to, for the role's answer.
        self.assertEqual(yantrik_harness.mcp_timeout("hand_off", {"role": "reviewer", "task": "x"}), 300.0)
        self.assertEqual(yantrik_harness.mcp_timeout("hand_off", {"wait_seconds": 240}), 540.0)


class SocketDiscoveryTests(unittest.TestCase):
    def test_an_explicit_socket_is_honoured_and_nothing_else_is_looked_at(self):
        # Pointing a harness at one desktop must never silently fall through to another.
        old = os.environ.get("YANTRIK_HARNESS_SOCKET")
        os.environ["YANTRIK_HARNESS_SOCKET"] = "/nowhere/harness.sock"
        try:
            self.assertIsNone(yantrik_harness.socket_path())
        finally:
            if old is None:
                os.environ.pop("YANTRIK_HARNESS_SOCKET", None)
            else:
                os.environ["YANTRIK_HARNESS_SOCKET"] = old

    def _looking(self, runtime):
        saved = {k: os.environ.get(k) for k in ("XDG_RUNTIME_DIR", "YANTRIK_HARNESS_SOCKET", "YANTRIK_MIND_RUN")}
        os.environ.pop("YANTRIK_HARNESS_SOCKET", None)
        os.environ.pop("YANTRIK_MIND_RUN", None)
        os.environ["XDG_RUNTIME_DIR"] = runtime

        def restore():
            for key, value in saved.items():
                if value is None:
                    os.environ.pop(key, None)
                else:
                    os.environ[key] = value
        self.addCleanup(restore)

    def test_the_shells_own_directory_is_found_and_one_others_can_write_is_not(self):
        runtime = tempfile.mkdtemp(prefix="harness-run-")
        self.addCleanup(shutil.rmtree, runtime, True)
        os.makedirs(os.path.join(runtime, "yantrik"), mode=0o700)
        sock = os.path.join(runtime, "yantrik", "harness.sock")
        Path(sock).touch()
        self._looking(runtime)
        self.assertEqual(yantrik_harness.socket_path(), sock)
        os.chmod(os.path.join(runtime, "yantrik"), 0o777)
        self.assertNotEqual(yantrik_harness.socket_path(), sock,
                            "a directory any account can write is not the desktop's")

    def test_another_accounts_tmp_directory_is_never_looked_in(self):
        # /tmp is shared: a /tmp/yantrik-<anything> is not this account's unless it is its uid.
        planted = tempfile.mkdtemp(prefix="yantrik-0000-", dir="/tmp")
        self.addCleanup(shutil.rmtree, planted, True)
        Path(planted, "harness.sock").touch()
        self._looking(tempfile.mkdtemp(prefix="harness-empty-"))
        self.assertNotEqual(yantrik_harness.socket_path(), os.path.join(planted, "harness.sock"))


class MemoryDirectoryTests(unittest.TestCase):
    def test_a_harness_memory_is_readable_by_its_account_only(self):
        data = tempfile.mkdtemp(prefix="memory-home-")
        self.addCleanup(shutil.rmtree, data, True)
        previous = os.environ.get("XDG_DATA_HOME")
        os.environ["XDG_DATA_HOME"] = data
        self.addCleanup(lambda: os.environ.pop("XDG_DATA_HOME", None) if previous is None
                        else os.environ.__setitem__("XDG_DATA_HOME", previous))
        db = yantrik_harness.memory_db("pi")
        os.makedirs(os.path.dirname(db), mode=0o755)
        os.chmod(os.path.dirname(db), 0o755)
        Path(db).write_text("x")
        os.chmod(db, 0o644)
        yantrik_harness.private_memory_dir("pi")
        self.assertEqual(os.stat(os.path.dirname(db)).st_mode & 0o777, 0o700)
        self.assertEqual(os.stat(db).st_mode & 0o777, 0o600)


class MindDirectoryTests(unittest.TestCase):
    """Where an agent process is started (#183): the desktop's own data directory, never $HOME.

    A coding agent reads the instruction files of its working directory and its parents, so a
    directory that is not the desktop's own — the harness service's $HOME above all — lets a
    person's own ~/CLAUDE.md steer the mind.
    """

    def setUp(self):
        self.data = tempfile.mkdtemp(prefix="mind-dir-")
        self.previous = os.environ.get("XDG_DATA_HOME")
        os.environ["XDG_DATA_HOME"] = self.data
        self.addCleanup(self.restore)

    def restore(self):
        if self.previous is None:
            os.environ.pop("XDG_DATA_HOME", None)
        else:
            os.environ["XDG_DATA_HOME"] = self.previous

    def test_a_conversation_gets_its_own_made_directory_under_the_data_home(self):
        where = yantrik_harness.mind_directory("pi", "c-abc123")
        self.assertEqual(where, os.path.join(self.data, "yantrik", "minds", "pi", "c-abc123"))
        self.assertTrue(os.path.isdir(where))
        self.assertNotEqual(where, os.path.expanduser("~"))

    def test_an_id_from_the_wire_cannot_name_a_directory_outside_the_tree(self):
        # The conversation id arrives over the harness socket; one carrying a path must stay a
        # single name inside minds/<harness>, whatever it spells.
        for sneaky in ("../../etc", "..", ".", "/home/me"):
            where = yantrik_harness.mind_directory("pi", sneaky)
            self.assertEqual(os.path.dirname(where),
                             os.path.join(self.data, "yantrik", "minds", "pi"))
            self.assertTrue(os.path.isdir(where))

    def test_a_harness_with_one_conversation_still_gets_a_directory_of_its_own(self):
        where = yantrik_harness.mind_directory("openclaw")
        self.assertEqual(where,
                         os.path.join(self.data, "yantrik", "minds", "openclaw", "main"))
        self.assertTrue(os.path.isdir(where))


class SummaryLineTests(unittest.TestCase):
    def test_a_bare_failure_carries_its_reason_on_the_same_line(self):
        answer = "failed (exit 1)\nREFUSED \u2014 nothing was run. refused: no card could be raised."
        self.assertEqual(
            yantrik_harness.summary_line(answer),
            "failed (exit 1) \u2014 REFUSED \u2014 nothing was run. refused: no card could be raised.",
        )

    def test_the_reason_is_found_when_a_note_comes_first(self):
        answer = "note: running in a sandbox\nfailed (exit 1)\nREFUSED \u2014 no card could be raised."
        self.assertEqual(
            yantrik_harness.summary_line(answer),
            "failed (exit 1) \u2014 REFUSED \u2014 no card could be raised.",
        )
        self.assertEqual(yantrik_harness.summary_line("a note\nfailed (exit 1)"), "a note")

    def test_other_answers_keep_their_first_line(self):
        self.assertEqual(yantrik_harness.summary_line("38 files moved\nmore"), "38 files moved")
        self.assertEqual(yantrik_harness.summary_line("failed (exit 2)"), "failed (exit 2)")


if __name__ == "__main__":
    unittest.main()
