import random
import unittest
from unittest.mock import patch

import numpy as np

from align import end_times
from report import pair, summarize
from run import Engine, Frame, align, interrupts, noise, overlap, rms, words


class ReplayTests(unittest.TestCase):
    def test_scoring(self):
        self.assertEqual(align(["a", "b", "c"], ["z", "b"])[1:4], (1, 0, 1))
        self.assertEqual(align(["a"], ["a", "b"])[1:4], (0, 1, 0))
        self.assertEqual(words("Who’s THERE?"), ["who's", "there"])

    def test_rolling(self):
        self.assertEqual(overlap(["a", "b", "b"], ["b", "b", "c"]), ["a", "b", "b", "c"])
        self.assertEqual(overlap(["a"], ["b"]), ["b"])

    def test_timing(self):
        with patch("run.clock", side_effect=[1, 2, 3]):
            f = Frame(["a", "b"])
            f.show(["a"], 0)
            f.show(["b"], 0)
            f.show(["a", "b"], 0, final=True)
        self.assertEqual(f.first, [1000, 2000])
        self.assertEqual(f.stable, [3000, 2000])
        self.assertEqual(f.edits, 1)

    def test_segment_boundary(self):
        class Segment:
            def AcceptWaveform(self, _):
                return True

            def Result(self):
                return '{"text":"go"}'

            def FinalResult(self):
                return '{}'

        e = Engine.__new__(Engine)
        e.child, e.done, e.rec = None, [], Segment()
        e.feed(bytes(640), 320, lambda w: None)
        self.assertEqual(e.finish(b"", None), ["go"])

    def test_snr(self):
        x = np.tile([0.1, -0.1], 8000)
        for db in (10, 20):
            mixed = noise(x, db, 3, 0, len(x))
            self.assertAlmostEqual(20*np.log10(rms(x)/rms(mixed-x)), db)
            np.testing.assert_array_equal(mixed, noise(x, db, 3, 0, len(x)))

    def test_stop_balance(self):
        with patch("run.synthetic", return_value=None):
            jobs = interrupts([(i, ["stop"]) for i in range(100)], random.Random(1786))
        for level in (-10, 0):
            group = [job for job in jobs if job[3] == level]
            self.assertEqual(len(group), 200)
            self.assertEqual(sum(job[0] is not None for job in group), 50)
            self.assertEqual(sum(job[2] for job in group), 50)
            self.assertTrue(all(40 <= job[4] <= 120 for job in jobs))

    def test_repeated_letter(self):
        logits = np.eye(3)[[1, 0, 1, 2, 1]]
        self.assertEqual(end_times(logits, "aa a", {"A": 1, "|": 2}), [60, 100])

    def test_missing(self):
        row = dict(id="5", words="2", first_ms="100|300", stable_ms="-|300",
                   final_ms="900", sub="1", ins="0", edits="1", skipped="0", group="x")
        row["del"] = "0"
        result = summarize([row], {"5": [90, 200]})
        self.assertEqual(result[4:8], ["55/100", "100/100", "900/900", "0/1"])
        self.assertEqual(pair(range(1, 101)), "50/95")
