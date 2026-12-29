"""A model that works longer than the Mind's own limit (round 3, item 1): the gateway writes a comment line (`: working`) while the answer
is silent, and the real Mind loop, which gives up after `request_timeout` without a byte, goes on and ends normally. Without the comment
lines the same stream ends the call (the control)."""

import json
import time
import unittest
from unittest import mock

from mind_rig import ChatRig
from support import said

import yantrik_mind
from plain_loop import ProviderError

LIMIT = 0.5


def slow_answer(upstream, gaps, comment):
    """An upstream that sends `comment` every `gap` seconds for `gaps` times (or nothing, with no comment), then the words."""

    def answer(h, body, tokens):
        upstream.bodies.append(body)
        h.send_response(200)
        h.send_header("content-type", "text/event-stream")
        h.end_headers()
        for _ in range(gaps):
            time.sleep(0.2)
            if comment:
                h.wfile.write(b": working\n\n")
                h.wfile.flush()
        chunk = {"id": "x", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {"role": "assistant", "content": "after a long think"}, "finish_reason": None}]}
        stop = {"id": "x", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}
        try:
            h.wfile.write(("data: " + json.dumps(chunk) + "\n\ndata: " + json.dumps(stop) + "\n\ndata: [DONE]\n\n").encode())
            h.wfile.flush()
        except OSError:
            pass  # the Mind had already given up

    return answer


class Silence(ChatRig):
    def setUp(self):
        patch = mock.patch.object(yantrik_mind.FrontConfig, "request_timeout", LIMIT)
        patch.start()
        self.addCleanup(patch.stop)
        super().setUp()

    def test_signs_of_life_every_200_ms_keep_a_call_that_lasts_three_times_the_limit_open(self):
        self.upstream.answer = slow_answer(self.upstream, 8, comment=True)
        started = time.monotonic()
        self.ask("think hard")
        self.assertGreater(time.monotonic() - started, 3 * LIMIT, "the model worked longer than the limit")
        self.assertIn("after a long think", said(self.recorder))

    def test_the_same_silence_without_them_ends_the_call_at_the_limit(self):
        self.upstream.answer = slow_answer(self.upstream, 0, comment=False)
        original = self.upstream.answer

        def silent(h, body, tokens):
            time.sleep(LIMIT * 3)
            try:
                original(h, body, tokens)
            except OSError:
                pass  # the Mind had already given up

        self.upstream.answer = silent
        with self.assertRaises(ProviderError):
            self.ask("think hard")


if __name__ == "__main__":
    unittest.main()
