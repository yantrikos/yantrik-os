"""Replay prepared public clips. No sound devices, network or OS actions."""
import argparse
import csv
from io import BytesIO
import json
import os
from pathlib import Path
import random
import re
import resource
import struct
import subprocess
import threading
import time

import numpy as np
from PIL import Image, ImageDraw
import psutil
from scipy.signal import resample_poly
import soundfile as sf
import vosk

clock = time.monotonic
STEP = 320
WORDS = ["stop", "wait", "cancel"]


def words(s):
    return re.findall("[a-z]+(?:'[a-z]+)*", s.lower().replace("’", "'"))


def align(ref, hyp):
    """Minimum edit path, with reference/hypothesis indices on matches."""
    prev = [(j, 0, j, 0, []) for j in range(len(hyp)+1)]
    for i, a in enumerate(ref):
        row = [(i+1, 0, 0, i+1, [])]
        for j, b in enumerate(hyp):
            cost, s, ins, d, pairs = prev[j]
            diag = ((cost, s, ins, d, pairs+[(i, j)]) if a == b else
                    (cost+1, s+1, ins, d, pairs))
            cost, s, ins, d, pairs = prev[j+1]
            drop = cost+1, s, ins, d+1, pairs
            cost, s, ins, d, pairs = row[j]
            add = cost+1, s, ins+1, d, pairs
            row.append(min(diag, drop, add, key=lambda x: x[0]))
        prev = row
    return prev[-1]


def overlap(old, new):
    for n in range(min(len(old), len(new)), 0, -1):
        if old[-n:] == new[:n]:
            return old[:-n] + new
    return new


class Frame:
    def __init__(self, ref):
        self.ref = ref
        self.first = [None]*len(ref)
        self.stable = self.first.copy()
        self.last = []
        self.edits = 0
        self.paint = ImageDraw.Draw(Image.new("L", (2048, 48)))
        self.paint.text((0, 0), "Listening", 255)

    def show(self, w, start, final=False):
        if self.last == w and not final:
            return
        self.paint.rectangle((0, 16, 2047, 47), 0)
        self.paint.text((0, 18), " ".join(w), 255)
        stamp = round(1000*(clock()-start))
        _, subs, _, deletions, _ = align(self.last, w)
        self.edits += subs+deletions
        matched = dict(align(self.ref, w)[4])
        for i in range(len(self.ref)):
            if i in matched:
                if self.first[i] is None:
                    self.first[i] = stamp
                if self.stable[i] is None:
                    self.stable[i] = stamp
            else:
                self.stable[i] = None
        self.last = w
        return stamp


class Engine:
    def __init__(self, root, name):
        self.name = name
        self.child = None
        if name in ("vosk", "grammar"):
            vosk.SetLogLevel(-1)
            self.model = vosk.Model(str(root/"models/vosk-model-small-en-us-0.15"))
        else:
            model = "base" if name == "base" else "tiny"
            self.child = subprocess.Popen([root/"candle", root/"models"/model],
                                          stdin=subprocess.PIPE, stdout=subprocess.PIPE)
            if self.child.stdout.readline() != b"ready\n":
                raise RuntimeError("Candle failed to load")

    def reset(self):
        if self.child is None:
            grammar = [json.dumps(WORDS+["[unk]"])] if self.name == "grammar" else []
            self.rec = vosk.KaldiRecognizer(self.model, 16000, *grammar)
            self.done = []
        self.job = None
        self.next = 4000
        self.skips = 0
        self.visible = []
        self.rolling = False

    def send(self, data):
        self.child.stdin.write(struct.pack("<I", len(data))+data)
        self.child.stdin.flush()

    def receive(self, partial):
        while True:
            line = self.child.stdout.readline()
            if not line:
                raise RuntimeError("Candle worker exited")
            w = words(line[2:].decode())
            if line.startswith(b"f "):
                return w
            partial(w)

    def feed(self, data, pos, show):
        if self.child is None:
            if self.rec.AcceptWaveform(data[pos*2-640:pos*2]):
                self.done += words(json.loads(self.rec.Result())["text"])
                partial = []
            else:
                partial = words(json.loads(self.rec.PartialResult()).get("partial", ""))
            self.visible = self.done + partial
            show(self.visible)
        elif self.name == "stream":
            if self.job and not self.job.is_alive():
                self.job.join()
                if self.result is None:
                    raise RuntimeError("stream decode failed")
                self.visible = overlap(self.visible, self.result) if self.rolling else self.result
                show(self.visible)
                self.job = None
            if pos >= self.next:
                self.next += 4000
                if self.job:
                    self.skips += 1
                else:
                    self.rolling = pos > 64000
                    self.send(data[max(0, pos-64000)*2:pos*2])
                    self.result = None
                    self.job = threading.Thread(target=self.window)
                    self.job.start()

    def window(self):
        self.result = self.receive(lambda w: None)

    def finish(self, data, show):
        if self.child is None:
            return self.done + words(json.loads(self.rec.FinalResult()).get("text", ""))
        if self.job:
            self.job.join()
            if self.result is None:
                raise RuntimeError("stream decode failed")
            self.skips += 1
        self.send(data)
        return self.receive(show)


class Monitor:
    def __init__(self):
        self.proc = psutil.Process()
        self.procs = [self.proc]
        self.state = "idle"
        self.samples = []
        self.stop = threading.Event()
        self.thread = threading.Thread(target=self.sample, daemon=True)
        self.thread.start()

    def sample(self):
        prev = clock()
        phase = self.state
        cpu = None
        while not self.stop.is_set():
            rss = total = 0
            for p in self.procs:
                c = p.cpu_times()
                total += c.user+c.system
                rss += p.memory_info().rss
            now = clock()
            if rss >= 4*1024**3:
                os._exit(2)
            if cpu is not None:
                self.samples.append((phase, now-prev, total-cpu, rss))
            phase = self.state
            prev, cpu = now, total
            self.stop.wait(0.1)


def pcm(x):
    return (np.clip(x, -1, 1)*32767).astype("<i2").tobytes()


def rms(x):
    return np.sqrt(np.mean(x*x))


def noise(x, snr, seed, start, end):
    if snr:
        rng = np.random.default_rng(seed)
        freq = np.fft.rfftfreq(len(x), 1/16000)
        pink = np.fft.irfft(np.fft.rfft(rng.normal(size=len(x))) /
                            np.sqrt(np.maximum(freq, 20)), n=len(x))
        x = x + pink * (rms(x[start:end])/rms(pink[start:end])) * 10**(-snr/20)
    return x / max(1, abs(x).max())


def times(values):
    return "|".join("-" if x is None else str(x) for x in values)


def recognize(engine, folder, trial):
    rep, row, snr = trial
    idx, group, start, end, ref = row
    raw = np.fromfile(folder/idx, "<f4")
    length = ((end+STEP-1)//STEP+40)*STEP
    x = np.pad(raw[:length], (0, max(0, length-len(raw))))
    data = pcm(noise(x, snr, int(idx)*100+snr, start, end))
    engine.reset()
    frame = Frame(ref)
    late = 0
    t = clock()
    show = lambda w: frame.show(w, t)
    for pos in range(STEP, length+1, STEP):
        target = t+pos/16000
        time.sleep(max(0, target-clock()))
        late = max(late, clock()-target)
        engine.feed(data, pos, show)
    result = engine.finish(data, show)
    stamp = frame.show(result, t, final=True)
    _, s, ins, d, _ = align(ref, result)
    return [rep, idx, group, snr, start//16, end//16, len(ref), s, ins, d, frame.edits,
            engine.skips, round(late*1000), stamp-end//16, times(frame.first), times(frame.stable)]

def synthetic(phrase):
    wav = subprocess.check_output(["espeak-ng", "--stdout", "-s", "155", phrase])
    x, sr = sf.read(BytesIO(wav))
    x = resample_poly(x, 16000, sr)
    if len(x) < 5*16000:
        raise ValueError("echo stimulus too short")
    return x/rms(x[:5*16000])


def interrupts(rows, rng):
    phrases = [
        "The next stop along this route is beside the library and the city museum.",
        "You can stop the recording by clicking the square beside the clock.",
        "I will read the first paragraph of the article you selected this morning.",
        "Your next meeting starts in twenty minutes in the main conference room.",
        "The weather should stay clear today with light winds later this afternoon.",
        "Here are the directions to the nearest train station from the town centre.",
    ]
    voices = [synthetic(p + " You can see the next steps on the screen.") for p in phrases]
    stops = [row for row in rows if row[-1] == ["stop"]]
    assert len(stops) == 100
    rng.shuffle(stops)
    trials = []
    for i, row in enumerate(stops + [None]*300):
        # No self-spoken stop during positive trials. Include it in 100 controls.
        choice = 2 + i % 4 if row else (i-100) % 6
        trials.append((row, voices[choice], choice < 2, -10*((i//4+i%2 if row else (i-100)//6) % 2), rng.randrange(40, 121)))
    rng.shuffle(trials)
    return trials


def interrupt(engine, folder, trial):
    row, voice, contains_stop, db, delay = trial
    output = voice[:80000]*0.05
    mic = np.pad(output, (delay*16, 0))[:80000]*10**(db/20)
    if row:
        idx, _, start, end, _ = row
        x = np.fromfile(folder/idx, "<f4")
        offset = 16000
        mic[offset:offset+len(x)] += x*0.05/rms(x[start:end])
        start += offset
        end += offset
    else:
        idx = "-"
    data = pcm(mic)
    engine.reset()
    detected = 0
    onset = finish = ""
    t = clock()
    for pos in range(STEP, 64001, STEP):
        time.sleep(max(0, t+pos/16000-clock()))
        engine.feed(data, pos, lambda w: None)
        if any(w in WORDS for w in engine.visible):
            cut = max(pos, int(np.ceil((clock()-t)*50))*STEP)
            if cut+1600 > len(output):
                raise RuntimeError("output overrun")
            output[cut:cut+1600] = 0
            time.sleep(max(0, t+(cut+1600)/16000-clock()))
            if rms(output[cut:cut+1600]) >= 10**(-50/20):
                raise RuntimeError("output not muted")
            detected = 1
            if row:
                onset, finish = (cut-start)//16, (cut-end)//16
            break
    if engine.job:
        engine.job.join()
        if engine.result is None:
            raise RuntimeError("stream decode failed")
        engine.skips += 1
    return [idx, db, delay, int(contains_stop), detected, onset, finish, engine.skips]


def run(args, make_engine=Engine):
    indices = []
    for line in (args.audio/"index").read_text().splitlines():
        i, group, a, b, text = line.split(" ", 4)
        indices.append((i, group, int(a), int(b), words(text)))
    rng = random.Random(1786)
    trials = []
    if args.stop:
        jobs = interrupts(indices, rng)
        columns = "id echo_db delay_ms contains_stop detected onset_ms end_ms skipped"
    else:
        for rep in range(1, args.repeats+1):
            jobs = [(rep, row, snr) for row in indices if row[1] != "extra" for snr in (0, 20, 10)]
            rng.shuffle(jobs)
            trials.extend(jobs)
        jobs = trials
        columns = ("pass id group snr_db onset_ms end_ms words sub ins del edits skipped "
                   "max_late_ms final_ms first_ms stable_ms")
    monitor = Monitor()
    time.sleep(5)
    monitor.state = "load"
    t = clock()
    engine = make_engine(args.root, args.engine)
    engine.reset()
    cold_ms = round(1000*(clock()-t))
    if engine.child:
        monitor.procs.append(psutil.Process(engine.child.pid))
    time.sleep(0.2)
    monitor.state = "armed"
    time.sleep(5)
    monitor.state = "speaking" if args.stop else "listening"
    time.sleep(0.12)
    with args.out.with_suffix(".csv").open("x") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(columns.split())
        for j, trial in enumerate(jobs[:args.limit]):
            w.writerow(interrupt(engine, args.audio, trial) if args.stop else
                       recognize(engine, args.audio, trial))
            if j % 10 == 0:
                f.flush()
    monitor.stop.set()
    monitor.thread.join()
    if engine.child:
        engine.child.stdin.close()
        assert engine.child.wait() == 0
    with args.out.with_suffix(".resources.csv").open("x") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["phase", "samples", "elapsed_s", "cpu_s", "peak_bytes", "load_ms"])
        for phase in dict.fromkeys(row[0] for row in monitor.samples):
            samples = [row for row in monitor.samples if row[0] == phase]
            w.writerow([phase, len(samples), round(sum(row[1] for row in samples), 3),
                        round(sum(row[2] for row in samples), 3), max(row[3] for row in samples),
                        cold_ms if phase == "load" else ""])


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("audio", type=Path)
    parser.add_argument("engine", choices=["vosk", "grammar", "stream", "tiny", "base"])
    parser.add_argument("out", type=Path)
    parser.add_argument("--limit", type=int)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--stop", action="store_true")
    args = parser.parse_args()
    if args.engine == "grammar" and not args.stop:
        parser.error("grammar is for --stop only")
    if args.stop and args.engine in ("base", "tiny"):
        parser.error("final-only engines cannot interrupt")
    budget = 2*1024**3
    resource.setrlimit(resource.RLIMIT_AS, (budget, budget))
    run(args)
