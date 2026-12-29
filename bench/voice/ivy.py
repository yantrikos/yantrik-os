"""One unpaced pass through Parakeet under QEMU user mode. No speed inference."""
import csv
from pathlib import Path
import random
import struct
import subprocess
import sys


def decode(root):
    import numpy as np
    import sherpa_onnx
    p = root/"parakeet"
    m = sherpa_onnx.OfflineRecognizer.from_transducer(
        encoder=str(p/"encoder.int8.onnx"), decoder=str(p/"decoder.int8.onnx"),
        joiner=str(p/"joiner.int8.onnx"), tokens=str(p/"tokens.txt"),
        feature_dim=128, num_threads=2, model_type="nemo_transducer")
    while header := sys.stdin.buffer.read(4):
        size, = struct.unpack("<I", header)
        if size > 32000*30:
            raise ValueError("oversize clip")
        data = sys.stdin.buffer.read(size)
        if len(data) != size:
            raise EOFError()
        stream = m.create_stream()
        stream.accept_waveform(16000, np.frombuffer(data, "<i2").astype("f")/32768)
        m.decode_stream(stream)
        print(" ".join(stream.result.text.split()), flush=True)


def replay(root, audio, output, emulator):
    import numpy as np
    from run import STEP, align, noise, pcm, words
    jobs = []
    for line in (audio/"index").read_text().splitlines():
        i, group, start, end, ref = line.split(" ", 4)
        if group != "extra":
            jobs.extend((i, group, int(start), int(end), words(ref), db) for db in (0, 20, 10))
    random.Random(1786).shuffle(jobs)
    cmd = [emulator, "-cpu", "IvyBridge", sys.executable, __file__, str(root)]
    with output.open("x") as file, subprocess.Popen(
            cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow("id group snr_db words sub ins del".split())
        for i, group, start, end, ref, db in jobs:
            raw = np.fromfile(audio/i, "<f4")
            length = ((end+STEP-1)//STEP+40)*STEP
            x = np.pad(raw[:length], (0, max(0, length-len(raw))))
            data = pcm(noise(x, db, int(i)*100+db, start, end))
            child.stdin.write(struct.pack("<I", len(data))+data)
            child.stdin.flush()
            result = child.stdout.readline()
            if not result:
                raise RuntimeError("emulator exited")
            _, s, ins, d, _ = align(ref, words(result.decode()))
            writer.writerow([i, group, db, len(ref), s, ins, d])
            file.flush()
        child.stdin.close()
        if child.wait() != 0:
            raise RuntimeError("emulator failed")


if __name__ == "__main__":
    if len(sys.argv) == 2:
        decode(Path(sys.argv[1]))
    else:
        replay(*map(Path, sys.argv[1:]))
