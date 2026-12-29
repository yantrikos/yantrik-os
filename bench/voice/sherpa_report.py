"""Derive follow-up tables from numeric inputs. Run from bench/voice."""
from collections import Counter
from pathlib import Path
import sys

from report import GROUPS, emit, pair, rows, summarize, table, values

NAMES = ["parakeet2", "parakeet4", "nemotron2"]
LEVELS = {"0": "clean", "20": "+20", "10": "+10"}


def condition(run, db):
    return [r for r in run if r["snr_db"] == db]


def score(run):
    total = sum(int(r["words"]) for r in run)
    err = sum(int(r[k]) for r in run for k in ("sub", "ins", "del"))
    commands = [r for r in run if r["group"] == "commands"]
    exact = sum(all(r[k] == "0" for k in ("sub", "ins", "del")) for r in commands)
    return f"{100*err/total:.1f}", f"{100*exact/len(commands):.1f}"


def key(row):
    return tuple(row[k] for k in ("id", "group", "snr_db", "words"))


def report(folder):
    ends = {r["id"]: values(r["end_ms"]) for r in rows(Path("results"), "ends")}
    baseline = rows(Path("results"), "vosk")
    assert len(ends) == 300 and len(baseline) == 2700
    runs = {n: rows(folder, n) for n in NAMES}
    print("# WSL CPU follow-up\n\nTimes in ms, median/p95. Three passes pooled.")
    for run in runs.values():
        for row, old in zip(run, baseline, strict=True):
            assert key(row) == key(old)
            for k in ("pass", "onset_ms", "end_ms"):
                assert row[k] == old[k]
    for group in ["All"]+GROUPS:
        print("\n## " + group)
        table(["Engine", "SNR", "Words", "WER %", "S/I/D counts", "Exact commands %",
               "First", "Stable", "Final", "Missing first/stable", "Edits/100", "Skipped"])
        for name, run in runs.items():
            for db, label in LEVELS.items():
                selected = [r for r in condition(run, db) if group in ("All", r["group"])]
                emit(name, label, *summarize(selected, ends))

    print("\n## Synthetic desktop requests\n\n40 prompts × three eSpeak voices per condition."
          " Content matches are a transcript proxy. No Mind or actions were invoked.")
    table(["Engine", "SNR", "Matched / 120", "US / 40", "GB / 40", "Scotland / 40",
           "Missing negation / 6"])
    for name in NAMES:
        desk = rows(folder, "desk-"+name)
        assert Counter((int(r["request"]), int(r["voice"]), r["snr_db"]) for r in desk) == Counter(
            (i, v, db) for i in range(1, 41) for v in range(1, 4) for db in LEVELS)
        for db, label in LEVELS.items():
            subset = condition(desk, db)
            matches = [sum(int(r["match"]) for r in subset if r["voice"] == v)
                       for v in ("1", "2", "3")]
            emit(name, label, sum(matches), *matches, sum(int(r["negative_lost"]) for r in subset))

    print("\n## Nemotron padding diagnostic\n\nClean audio only. Nominal silence is 800 ms."
          " The extra 300 ms is synthetic. These trials are excluded from the scores above.")
    table(["Extra padding", "Commands exact / 120", "Commands empty / 120",
           "Requests matched / 120", "Requests empty / 120", "Missing negation / 6"])
    for before, after in [("300", "0"), ("0", "300")]:
        controls, prompts = [[r for r in rows(folder, fn) if r["extra_before_ms"] == before
                              and r["extra_after_ms"] == after]
                             for fn in ("padding", "desk-padding")]
        assert len(controls) == len(prompts) == 120
        assert len({r["id"] for r in controls}) == len({(r["request"], r["voice"])
                                                        for r in prompts}) == 120
        emit("before" if before == "300" else "after",
             *(sum(int(r[k]) for r in controls) for k in ("exact", "empty")),
             *(sum(int(r[k]) for r in prompts) for k in ("match", "empty", "negative_lost")))

    print("\n## Parakeet under Ivy Bridge user-mode emulation\n\n"
          "One unpaced pass, two inference threads. No hardware timings.")
    emulated = rows(folder, "ivy")
    assert list(map(key, emulated)) == list(map(key, baseline[:900]))
    table(["SNR", "WER %", "Exact commands %", "Rows with different S/I/D vs native / 300"])
    for db, label in LEVELS.items():
        group = condition(emulated, db)
        native = condition(runs["parakeet2"][:900], db)
        differences = sum(any(r[k] != s[k] for k in ("sub", "ins", "del"))
                          for r, s in zip(group, native, strict=True))
        emit(label, *score(group), differences)

    print("\n## Process measurements\n\nLag is the worst chunk delivery delay per clip.")
    table(["Engine", "Load ms", "Idle cores", "Armed cores", "Active cores",
           "Added peak MiB", "Lag median/p95", "Lag max"])
    for name, run in runs.items():
        phases = {r["phase"]: r for r in rows(folder, name+".resources")}
        lag = [int(r["max_late_ms"]) for r in run]
        peak = max(int(r["peak_bytes"]) for r in phases.values())
        cpu = [float(phases[k]["cpu_s"])/float(phases[k]["elapsed_s"])
               for k in ("idle", "armed", "listening")]
        emit(name, phases["load"]["load_ms"], *(f"{n:.3f}" for n in cpu),
             round((peak-int(phases["idle"]["peak_bytes"]))/2**20), pair(lag), max(lag))


if __name__ == "__main__":
    report(Path(sys.argv[1]))
