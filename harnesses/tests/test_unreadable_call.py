"""A call that the provider would not take from its own model is asked for again (#2066): Groq says so in the middle of the stream, after
the thinking, and the request of the person ended there with the machine's address and a schema error."""

import io
import json
import unittest
import urllib.error

import support  # noqa: F401  (the paths)
from support import recording_turn, said
import mind_memory
import plain_loop
import yantrik_mind

WORDS = ("Tool call validation failed: tool call validation failed: parameters for tool os_act did not match schema: errors: "
         "[missing properties: 'still_to_do']")
CHANNEL = "Tool call validation failed: attempted to call tool 'os_act<|channel|>commentary' which was not in request.tools"


class Provider:
    """Refuses its model's call `times` times, then answers."""

    def __init__(self, times, how="stream", words=WORDS, said=""):
        self.left, self.how, self.words, self.said, self.asked = times, how, words, said, 0

    def __call__(self, request, timeout=None):
        self.asked += 1
        error = {"error": {"message": self.words, "type": "invalid_request_error", "code": "tool_use_failed"}}
        if self.left:
            self.left -= 1
            if self.how == "400":
                raise urllib.error.HTTPError(request.full_url, 400, "Bad Request", {}, io.BytesIO(json.dumps(error).encode()))
            frames = [{"choices": [{"delta": {"reasoning": "Let me write the second note."}}]}]
            frames += [{"choices": [{"delta": {"content": self.said}}]}] if self.said else []
            frames.append(error)
        else:
            frames = [{"choices": [{"delta": {"content": "Both are there."}, "finish_reason": "stop"}]}]
        return io.BytesIO(b"".join(b"data: " + json.dumps(f).encode() + b"\n\n" for f in frames) + b"data: [DONE]\n\n")


class AskedAgain(unittest.TestCase):
    def ask(self, provider):
        class Config(yantrik_mind.FrontConfig):
            def reload(self):
                self.base_url, self.api_key = "http://127.0.0.1:7460/v1", "ygw-" + "0" * 64

        class Desktop:
            def call(self, name, *a):
                return "fine", False
        front = yantrik_mind.MindFront(Config("/nowhere"), mind_memory.MindTools(Desktop(), lambda c, t: None), log=lambda m: None,
                                       opener=provider)
        turn, recorder = recording_turn("make both notes")
        try:
            front.answer(turn)
        except plain_loop.ProviderError as exc:
            return recorder, str(exc)
        return recorder, ""

    def test_a_call_that_could_not_be_read_is_asked_for_again(self):
        for how in ("stream", "400"):
            for words in (WORDS, CHANNEL):
                for times in (1, 2):
                    provider = Provider(times, how, words)
                    recorder, failed = self.ask(provider)
                    self.assertEqual((failed, provider.asked), ("", times + 1), (how, times))
                    self.assertIn("Both are there.", said(recorder))

    def test_after_the_third_the_person_reads_a_sentence_of_theirs(self):
        provider = Provider(9)
        _, failed = self.ask(provider)
        self.assertEqual((failed, provider.asked), (plain_loop.UNREADABLE_WORDS, 3))
        for inside in ("127.0.0.1", "schema", "still_to_do", "os_act", "validation"):
            self.assertNotIn(inside, failed)

    def test_words_that_were_shown_are_not_shown_twice(self):
        provider = Provider(1, said="Now the second one. ")
        _, failed = self.ask(provider)
        self.assertEqual((failed, provider.asked), (plain_loop.UNREADABLE_WORDS, 1))


if __name__ == "__main__":
    unittest.main()
