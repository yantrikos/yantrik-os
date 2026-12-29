"""Independent CTC reference timestamps, in ms from clip start."""
import csv
import json
from pathlib import Path
import sys

import numpy as np
import onnxruntime as ort


def end_times(logits, ref, vocab):
    # Viterbi path through alternating blank / letter states. A repeated
    # letter must pass through the blank before the next letter.
    text = "|".join(ref.upper().split())
    labels = np.zeros(2*len(text)+1, dtype=int)
    labels[1::2] = [vocab[c] for c in text]
    skip = (labels != 0) & (labels != np.roll(labels, 2))
    skip[:2] = False
    scores = np.full(len(labels), -np.inf)
    scores[0] = 0
    history = []
    for frame in logits:
        moves = np.stack([scores, np.roll(scores, 1), np.roll(scores, 2)])
        moves[1, 0] = -np.inf
        moves[2, ~skip] = -np.inf
        history.append(moves.argmax(axis=0))
        scores = moves.max(axis=0) + frame[labels]
    state = len(labels)-2+scores[-2:].argmax()
    if not np.isfinite(scores[state]):
        raise ValueError("reference cannot be aligned")
    path = []
    for move in reversed(history):
        path.append(state)
        state -= move[state]
    frames = np.array(path[::-1])
    ends = []
    for i, char in enumerate(text):
        if i == len(text)-1 or text[i+1] == "|":
            ends.append(int(20*(np.flatnonzero(frames == 2*i+1)[-1]+1)))
    return ends


def make(root, audio, output):
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 1
    opts.inter_op_num_threads = 1
    model = ort.InferenceSession(str(root/"models/align.onnx"), opts,
                                 providers=["CPUExecutionProvider"])
    vocab = json.loads((root/"models/vocab.json").read_text())
    with output.open("x") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["id", "end_ms"])
        for line in (audio/"index").read_text().splitlines():
            idx, group, _, end, text = line.split(" ", 4)
            if group == "extra":
                continue
            if group == "commands":
                ends = [int(end)//16]
            else:
                x = np.fromfile(audio/idx, "<f4")
                x = (x-x.mean())/np.sqrt(x.var()+1e-7)
                logits = model.run(None, {"input_values": x[None, :]})[0][0]
                ends = end_times(logits, text, vocab)
            w.writerow([idx, "|".join(map(str, ends))])


if __name__ == "__main__":
    make(*map(Path, sys.argv[1:]))
