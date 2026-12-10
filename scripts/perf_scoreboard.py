#!/usr/bin/env python3
"""Parsing and budget checks for perf-scoreboard.sh. Pure functions; tests in perf-scoreboard-test/."""
import json, re, statistics, sys

def parse_boot_ms(journal, frame_re=r"first frame|first-frame"):
    """Journal lines `-o short-monotonic`: '[   12.345678] host unit[pid]: msg'. Kernel start is 0;
    returns the stamp (ms) of the first line from the shell matching frame_re, or None."""
    for line in journal.splitlines():
        m = re.match(r"\s*\[\s*([0-9]+\.[0-9]+)\]\s+\S+\s+(\S+?)(?:\[\d+\])?:\s*(.*)", line)
        if m and "yantrik" in m.group(2) and re.search(frame_re, m.group(3), re.I):
            return round(float(m.group(1)) * 1000)
    return None

def median(xs):
    return statistics.median(xs) if xs else None

def cpu_pct(ticks_before, ticks_after, seconds, clk_tck=100):
    return round(100.0 * (ticks_after - ticks_before) / clk_tck / seconds, 3)

def parse_budgets(text):
    out = {}
    for line in text.splitlines():
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        k, _, v = [p.strip() for p in line.partition("=")]
        out[k] = None if v == "record" else float(v)
    return out

def check(result, budgets):
    """Returns failure strings: measure, number, budget. Missing or skipped values never fail."""
    pairs = [("launch_ms", {n: v for n, v in result.get("launch_ms", {}).items()}),
             ("idle_cpu_pct", result.get("idle_cpu_pct")),
             ("transition_ms", result.get("transition_worst_frame_ms"))]
    fails = []
    for key, val in pairs:
        budget = budgets.get(key)
        vals = val.items() if isinstance(val, dict) else [(None, val)]
        for name, v in vals:
            if budget is not None and v is not None and v > budget:
                label = f"{key}[{name}]" if name else key
                fails.append(f"{label}: {v} over budget {budget:g}")
    return fails

if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "boot":
        print(parse_boot_ms(sys.stdin.read()) or "")
    elif cmd == "median":
        print(median([float(x) for x in sys.argv[2:]]) or "")
    elif cmd == "cpu":
        print(cpu_pct(*(float(x) for x in sys.argv[2:5])))
    elif cmd == "check":
        res = json.load(open(sys.argv[2])); bud = parse_budgets(open(sys.argv[3]).read())
        fails = check(res, bud)
        for f in fails: print("OVER BUDGET " + f, file=sys.stderr)
        sys.exit(1 if fails else 0)
