"""Select public test material in a private tmpfs. No microphone or playback."""
from collections import Counter, defaultdict
from io import BytesIO
from pathlib import Path
import os
import re
import subprocess
import sys
import tarfile

import numpy as np
import pyarrow.parquet as pq
from scipy.signal import resample_poly
import soundfile as sf

SOURCES = {
    "commands": "https://storage.googleapis.com/download.tensorflow.org/data/speech_commands_test_set_v0.02.tar.gz",
    "librispeech": "openslr/librispeech_asr/resolve/71cacbfb7e2354c4226d01e70d77d5fca3d04ba1/all/test.clean/0000.parquet",
    "mandarin": "mispeech/speechocean762/resolve/06385584fad212b26134c656fdd3ccf9f093f33e/data/test-00000-of-00001.parquet",
}
for group, path in {
    "scottish": "00002-f29398ad833a005d",
    "welsh": "00002-295532a766106885",
    "northern": "00001-9372d2899e0c3bf8",
    "southern": "00006-4871f5f893725459",
}.items():
    SOURCES[group] = ("ylacombe/english_dialects/resolve/ed3d69abb765fd304ccdcc646ec6ca3c49740d15/"
                      f"{group}_female/train-00000-of-{path}.parquet")
for voice, sha in {
    "aup": "41de417de0d93572", "axb": "863cd0f96170f165",
    "gka": "d51cbe57b5d97773", "ksp": "9ced0bf06f5c5d93",
    "slp": "35f0fcd1a74aeb03",
}.items():
    SOURCES[voice] = ("MikhailT/cmu-arctic/resolve/b88ad416e092c4dfdffc6071f4b8e2d057a160f9/"
                      f"data/{voice}-00000-of-00001-{sha}.parquet")


def decode(data):
    x, rate = sf.read(BytesIO(data), dtype="float32", always_2d=True)
    x = x.mean(axis=1)
    if rate != 16000:
        x = resample_poly(x, 16000, rate)
    return x - x.mean()


def bounds(x):
    bins = x[:len(x)//160*160].reshape(-1, 160)
    level = np.sqrt(np.mean(bins**2, axis=1))
    active = np.where(level >= level.max() * 0.05)[0]
    return int(active[0]*160), int((active[-1]+1)*160)


def select(folder):
    with tarfile.open(folder/"commands", "r:gz") as archive:
        seen = defaultdict(set)
        for item in sorted(archive, key=lambda item: item.name):
            path = Path(item.name)
            tag = path.parent.name
            if tag not in {"up", "down", "left", "right", "go", "stop"}:
                continue
            speaker = path.name.split("_nohash_")[0]
            if speaker in seen[tag] or len(seen[tag]) >= (100 if tag == "stop" else 20):
                continue
            x = decode(archive.extractfile(item).read())
            start, end = bounds(x)
            if end-start < 1600:
                continue
            seen[tag].add(speaker)
            yield "commands" if len(seen[tag]) <= 20 else "extra", speaker, tag, x

    used = set()
    for key in list(SOURCES)[1:]:
        group = "indian" if len(key) == 3 else key
        count = {"mandarin": 60, "librispeech": 28, "indian": 12}.get(group, 8)
        per = {"mandarin": 4, "librispeech": 2, "indian": 12}.get(group, 2)
        speakers = Counter()
        for batch in pq.ParquetFile(folder/key).iter_batches(batch_size=24, use_threads=False):
            for row in batch.to_pylist():
                if int(row.get("age", 18)) < 18:
                    continue
                speaker = str(row.get("speaker_id", row.get("speaker")))
                if speakers[speaker] >= per:
                    continue
                t = row["text"].lower().replace("’", "'")
                if re.search("[0-9]", t):
                    continue
                ref = " ".join(re.findall("[a-z]+(?:'[a-z]+)*", t))
                if ref in used or not (6 <= len(ref.split()) <= 15):
                    continue
                x = decode(row["audio"]["bytes"])
                if not (32000 <= len(x) <= 112000):
                    continue
                used.add(ref)
                speakers[speaker] += 1
                yield group, speaker, ref, x
                count -= 1
                if not count:
                    break
            if not count:
                break
        if count:
            raise ValueError((key, count, speakers))


def prepare(folder):
    if not folder.resolve().is_relative_to("/dev/shm") or folder.stat().st_mode & 0o077:
        raise ValueError("Use a private mktemp -d /dev/shm/voice.XXXXXXXX directory")
    for key, url in SOURCES.items():
        if not url.startswith("https:"):
            url = "https://huggingface.co/datasets/" + url
        if not (folder/key).exists():
            subprocess.run(["curl", "-fsSL", "--retry", "3", "--max-time", "600",
                            "-o", folder/(key+".tmp"), url], check=True)
            (folder/(key+".tmp")).rename(folder/key)
    ids = defaultdict(set)
    with (folder/"index").open("w") as index:
        for i, (group, speaker, ref, x) in enumerate(select(folder)):
            ids[group].add(speaker)
            x.astype("<f4").tofile(folder/str(i))
            print(i, group, *bounds(x), ref, file=index)
    print(i+1, {k: len(v) for k, v in ids.items()})
    assert i+1 == 380 and len(ids["commands"]) >= 24
    for key in SOURCES:
        (folder/key).unlink()


if __name__ == "__main__":
    os.umask(0o077)
    prepare(Path(sys.argv[1]))
