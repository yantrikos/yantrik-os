"""Sherpa CPU backends for the original replay. Same inputs, clock and scoring."""
import argparse
from pathlib import Path
import resource

import numpy as np
import sherpa_onnx

from run import STEP, run, words


class Sherpa:
    child = None

    def __init__(self, root, name, threads):
        folder = root/name
        config = {k: str(folder/f"{k}.int8.onnx") for k in ("encoder", "decoder", "joiner")}
        config.update(tokens=str(folder/"tokens.txt"), num_threads=threads, feature_dim=128)
        self.online = name == "nemotron"
        if self.online:
            self.rec = sherpa_onnx.OnlineRecognizer.from_transducer(**config)
        else:
            self.rec = sherpa_onnx.OfflineRecognizer.from_transducer(
                **config, model_type="nemo_transducer")

    def reset(self):
        self.skips = 0
        self.stream = self.rec.create_stream()

    def feed(self, data, pos, show):
        if self.online:
            chunk = np.frombuffer(data, "<i2", STEP, (pos-STEP)*2)
            self.stream.accept_waveform(16000, chunk.astype("f")/32768)
            while self.rec.is_ready(self.stream):
                self.rec.decode_stream(self.stream)
                show(words(self.rec.get_result(self.stream)))

    def finish(self, data, show):
        if self.online:
            self.stream.input_finished()
            while self.rec.is_ready(self.stream):
                self.rec.decode_stream(self.stream)
            self.text = self.rec.get_result(self.stream)
        else:
            x = np.frombuffer(data, "<i2").astype("f")/32768
            self.stream.accept_waveform(16000, x)
            self.rec.decode_stream(self.stream)
            self.text = self.stream.result.text
        return words(self.text)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("audio", type=Path)
    parser.add_argument("engine", choices=["parakeet", "nemotron"])
    parser.add_argument("threads", type=int, choices=[2, 4])
    parser.add_argument("out", type=Path)
    parser.add_argument("--limit", type=int)
    args = parser.parse_args()
    resource.setrlimit(resource.RLIMIT_AS, (4*1024**3, 4*1024**3))
    args.stop = False
    args.repeats = 3
    run(args, lambda root, name: Sherpa(root, name, args.threads))
