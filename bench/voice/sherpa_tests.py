"""No weights, network or sound devices required."""
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

import numpy as np

from requests_test import REQUESTS, VOICES, content
from run import STEP, pcm
from sherpa import Sherpa


class FollowupTests(unittest.TestCase):
    def test_no_prompt_collisions(self):
        self.assertEqual(len(REQUESTS), 40)
        self.assertEqual(len(set(VOICES)), 3)
        self.assertEqual(len({tuple(content(t)) for t in REQUESTS}), 40)

    def test_variants(self):
        self.assertEqual(content("Turn the sound down to 25%."),
                         content("turn sound down to twenty five percent"))
        self.assertEqual(content("What's on tomorrow?"), content("what is on tomorrow"))
        self.assertEqual(content("at 9:00"), content("at nine"))

    def test_polarity_direction_and_quantity(self):
        for a, b in [("don't send it", "send it"), ("next song", "previous song"),
                     ("down to 25%", "down by 25%"), ("25%", "50%"),
                     ("mute", "unmute"), ("in 15 minutes", "in 50 minutes")]:
            self.assertNotEqual(content(a), content(b))

    def test_offline_once(self):
        with patch("sherpa.sherpa_onnx.OfflineRecognizer") as factory:
            engine = Sherpa(Path("fake"), "parakeet", 4)
        self.assertEqual(factory.from_transducer.call_args.kwargs["num_threads"], 4)
        engine.reset()
        x = pcm(np.ones(STEP))
        engine.feed(x, STEP, Mock())
        engine.rec.decode_stream.assert_not_called()
        engine.stream.result.text = "Open Notes."
        self.assertEqual(engine.finish(x, Mock()), ["open", "notes"])
        engine.rec.decode_stream.assert_called_once_with(engine.stream)

    def test_online_chunks_and_tail(self):
        with patch("sherpa.sherpa_onnx.OnlineRecognizer"):
            engine = Sherpa(Path("fake"), "nemotron", 2)
        engine.reset()
        engine.rec.is_ready.side_effect = [False, True, False, True, False]
        engine.rec.get_result.side_effect = ["Go", "Go back"]
        data = pcm(np.repeat([0.5, -0.5], STEP))
        show = Mock()
        for pos in (STEP, STEP*2):
            engine.feed(data, pos, show)
        show.assert_called_once_with(["go"])
        calls = engine.stream.accept_waveform.call_args_list
        np.testing.assert_allclose(calls[0].args[1], 0.5, atol=1e-4)
        np.testing.assert_allclose(calls[1].args[1], -0.5, atol=1e-4)
        self.assertEqual(engine.finish(data, show), ["go", "back"])
        engine.stream.input_finished.assert_called_once()
