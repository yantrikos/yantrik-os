"""Diagnostic only. Vary clean command padding without changing the scored replay."""
import csv
from pathlib import Path
import sys

import numpy as np

from run import STEP, pcm, words
from sherpa import Sherpa
from requests_test import REQUESTS, VOICES, content, synth


def diagnostic(root, audio, output):
    model = Sherpa(root, "nemotron", 2)
    with output.open("x") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["id", "extra_before_ms", "extra_after_ms", "exact", "empty"])
        for line in (audio/"index").read_text().splitlines():
            i, group, _, end, text = line.split(" ", 4)
            if group != "commands":
                continue
            raw = np.fromfile(audio/i, "<f4")
            length = ((int(end)+STEP-1)//STEP+40)*STEP
            for before, after in [(0, 300), (300, 0)]:
                x = np.pad(raw[:length], (before*16, max(0, length-len(raw))+after*16))
                data = pcm(x)
                model.reset()
                for pos in range(STEP, len(x)+1, STEP):
                    model.feed(data, pos, lambda _: None)
                got = model.finish(data, lambda _: None)
                w.writerow([i, before, after, int(got == words(text)), int(not got)])
            f.flush()


def synthetic_diagnostic(root, output):
    model = Sherpa(root, "nemotron", 2)
    with output.open("x") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["request", "voice", "extra_before_ms", "extra_after_ms",
                    "match", "empty", "negative_lost"])
        for i, phrase in enumerate(REQUESTS):
            ref = content(phrase)
            for v, voice in enumerate(VOICES):
                raw, _, _ = synth(voice, phrase)
                for before, after in [(0, 300), (300, 0)]:
                    x = np.pad(raw, (before*16, after*16))
                    data = pcm(x/max(1, abs(x).max()))
                    model.reset()
                    for pos in range(STEP, len(x)+1, STEP):
                        model.feed(data, pos, lambda _: None)
                    model.finish(data, lambda _: None)
                    hyp = content(model.text)
                    w.writerow([i+1, v+1, before, after, int(hyp == ref), int(not hyp),
                                int("not" in ref and "not" not in hyp)])
            f.flush()


if __name__ == "__main__":
    if len(sys.argv) == 3:
        synthetic_diagnostic(*map(Path, sys.argv[1:]))
    else:
        diagnostic(*map(Path, sys.argv[1:]))
