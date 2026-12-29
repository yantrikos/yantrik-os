"""Regenerate the WSL tables from measurements only. No models needed."""
import csv
from collections import Counter
from math import ceil
from pathlib import Path
from statistics import median
import sys

ENGINES = ["vosk", "stream", "tiny", "base"]
GROUPS = ["commands", "librispeech", "scottish", "welsh", "northern", "southern",
          "indian", "mandarin"]


def rows(folder, name):
    with (folder/(name+".csv")).open() as f:
        return list(csv.DictReader(f))


def values(s):
    return [None if v == "-" else int(v) for v in s.split("|")]


def pair(xs):
    if not xs:
        return "–"
    return f"{median(xs):.0f}/{sorted(xs)[ceil(.95*len(xs))-1]}"


def table(header):
    print("\n| " + " | ".join(header) + " |")
    print("|" + "---|"*len(header))


def emit(*cells):
    print("|", " | ".join(map(str, cells)), "|")


def summarize(clips, ends):
    first, stable, final = [], [], []
    n = s = ins = d = edits = skipped = exact = cmds = 0
    for row in clips:
        ref = ends[row["id"]]
        n += len(ref)
        assert len(ref) == int(row["words"])
        for column, result in [("first_ms", first), ("stable_ms", stable)]:
            times = values(row[column])
            assert len(times) == len(ref)
            result.extend(t-end for t, end in zip(times, ref) if t is not None)
        final.append(int(row["final_ms"]))
        sub, add, drop = [int(row[k]) for k in ("sub", "ins", "del")]
        s += sub
        ins += add
        d += drop
        edits += int(row["edits"])
        skipped += int(row["skipped"])
        if row["group"] == "commands":
            cmds += 1
            exact += int(sub+add+drop == 0)
    assert len(stable) == n-s-d
    return [n, f"{100*(s+ins+d)/n:.1f}", f"{s}/{ins}/{d}",
            f"{100*exact/cmds:.1f}" if cmds else "–", pair(first), pair(stable),
            pair(final), f"{n-len(first)}/{n-len(stable)}", f"{100*edits/n:.1f}", skipped]


def report(folder):
    ends = {r["id"]: values(r["end_ms"]) for r in rows(folder, "ends")}
    assert len(ends) == 300
    runs = {name: rows(folder, name) for name in ENGINES}
    for run in runs.values():
        assert Counter((r["pass"], r["id"], r["snr_db"]) for r in run) == Counter(
            (str(p), i, db) for i in ends for db in ["0", "20", "10"] for p in range(1, 4))
        assert Counter(r["group"] for r in run) == dict(zip(GROUPS, [
            n*9 for n in (120, 28, 8, 8, 8, 8, 60, 60)]))
    print("# CPU replay in WSL\n\nTimes in ms, median/p95. All three passes pooled.")
    header = ["Engine", "SNR", "Words", "WER %", "S/I/D counts", "Exact commands %",
              "First", "Stable", "Final", "Missing first/stable", "Edits/100", "Skipped"]
    for group in ["All"] + GROUPS:
        print("\n## " + group)
        table(header)
        for name, run in runs.items():
            for db in ["0", "20", "10"]:
                subset = [r for r in run if r["snr_db"] == db and
                          (group == "All" or r["group"] == group)]
                emit(name, "clean" if db == "0" else "+"+db, *summarize(subset, ends))

    print("\n## Interruptions\n\nTimes include only successful detections.")
    table(["Engine", "Echo dB", "Hits/trials", "Early", "False/trials", "False with stop/trials",
           "From onset", "From end", "Skipped"])
    stops = ["stop-grammar", "stop-vosk", "stop-stream"]
    for name in stops:
        data = rows(folder, name)
        assert len(data) == 400
        assert len({r["id"] for r in data if r["id"] != "-"}) == 100
        for db in ["all", "0", "-10"]:
            trials = [r for r in data if db == "all" or r["echo_db"] == db]
            pos = [r for r in trials if r["id"] != "-"]
            hits = [r for r in pos if r["detected"] == "1" and int(r["onset_ms"]) >= 0]
            neg = [r for r in trials if r["id"] == "-"]
            self_stop = [r for r in neg if int(r["contains_stop"])]
            assert len(neg) == 3*len(pos) and len(self_stop) == len(pos)

            def false(controls):
                return f"{sum(int(r['detected']) for r in controls)}/{len(controls)}"

            emit(name, db, f"{len(hits)}/{len(pos)}", sum(int(r["detected"]) for r in pos)-len(hits),
                 false(neg), false(self_stop),
                 pair([int(r["onset_ms"]) for r in hits]), pair([int(r["end_ms"]) for r in hits]),
                 sum(int(r["skipped"]) for r in trials))

    print("\n## Process measurements\n\nEach active run has its own idle baseline.")
    table(["Engine", "Load ms", "Idle cores", "Armed cores", "Active cores",
           "Idle MiB", "Armed MiB", "Active MiB", "Added peak MiB", "Max late ms"])
    for name in ENGINES+stops:
        data = {r["phase"]: r for r in rows(folder, name+".resources")}
        phases = ["idle", "armed", "speaking" if name in stops else "listening"]
        cpu = [float(data[p]["cpu_s"])/float(data[p]["elapsed_s"]) for p in phases]
        rss = [int(data[p]["peak_bytes"])/2**20 for p in phases]
        peak = max(int(r["peak_bytes"]) for r in data.values())/2**20
        emit(name, data["load"]["load_ms"], *(f"{n:.3f}" for n in cpu),
             *(round(n) for n in rss), round(peak-rss[0]),
             max(int(r["max_late_ms"]) for r in runs[name]) if name in runs else "–")


if __name__ == "__main__":
    report(Path(sys.argv[1]))
