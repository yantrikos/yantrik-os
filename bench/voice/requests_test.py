"""Synthetic content-retention check. Nothing is sent to a Mind or executed."""
import csv
from io import BytesIO
from pathlib import Path
import random
import re
import subprocess
import sys

import numpy as np
from scipy.signal import resample_poly
import soundfile as sf

from prepare import bounds
from run import STEP, noise, pcm
from sherpa import Sherpa


REQUESTS = (
    "open notes", "open the calendar", "open the browser", "open settings",
    "show my downloads", "show my documents", "open the calculator", "open the terminal",
    "close this window", "minimize this window", "maximize this window", "restore this window",
    "switch to the next window", "switch to the previous window", "show the desktop",
    "turn the sound down to twenty five percent", "set the volume to thirty percent",
    "set the brightness to fifty percent", "mute the microphone", "unmute the microphone",
    "pause the music", "play the next song", "play the previous song", "what time is it",
    "what's on tomorrow", "what's on my calendar today", "when is my next meeting",
    "show my meetings next week", "remind me tomorrow at nine to call the dentist",
    "remind me in ten minutes to check the oven", "set a timer for fifteen minutes",
    "cancel the timer", "start a new note", "find the note about the garden",
    "read the last paragraph", "summarize this page", "stop reading",
    "don't close this window", "don't send the message", "cancel that reminder",
)
VOICES = ("en-us", "en-gb+f3", "en-gb-scotland")
NUMBERS = {"25": "twenty five", "30": "thirty", "50": "fifty",
           "9": "nine", "10": "ten", "15": "fifteen"}


def content(text):
    # Preserve numbers, direction, polarity, objects, dates and times.
    text = text.lower().replace("’", "'").replace("%", " percent ")
    text = text.replace("what's", "what is").replace("don't", "do not")
    text = re.sub(r"\b9:00\b", "nine", text)
    text = re.sub(r"\b\d+\b", lambda m: NUMBERS.get(m[0], m[0]), text)
    return [w for w in re.findall(r"[a-z]+|\d+", text)
            if w not in {"a", "the", "please"}]


def synth(voice, phrase):
    audio = subprocess.check_output(["espeak-ng", "--stdout", "-v", voice, "-s", "155", phrase])
    raw, rate = sf.read(BytesIO(audio))
    x = resample_poly(raw, 16000, rate)
    start, end = bounds(x)
    length = ((end+STEP-1)//STEP+40)*STEP
    return np.pad(x[:length], (0, max(0, length-len(x)))), start, end


def main(root, model, n, out):
    engine = Sherpa(Path(root), model, int(n))
    jobs = [(i, v) for i in range(len(REQUESTS)) for v in range(len(VOICES))]
    random.Random(1786).shuffle(jobs)
    with Path(out).open("x") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["request", "voice", "snr_db", "match", "negative_lost"])
        for i, v in jobs:
            ref = content(REQUESTS[i])
            x, start, end = synth(VOICES[v], REQUESTS[i])
            for db in (0, 20, 10):
                data = pcm(noise(x, db, 1786000+i*1000+v*100+db, start, end))
                engine.reset()
                if engine.online:
                    for pos in range(STEP, len(x)+1, STEP):
                        engine.feed(data, pos, lambda _: None)
                engine.finish(data, lambda _: None)
                hyp = content(engine.text)
                w.writerow([i+1, v+1, db, int(hyp == ref),
                            int("not" in ref and "not" not in hyp)])
            f.flush()


if __name__ == "__main__":
    main(*sys.argv[1:])
