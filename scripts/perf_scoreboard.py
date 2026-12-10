#!/usr/bin/env python3
"""The performance scoreboard (#1600). Run through scripts/perf-scoreboard.sh, as the person, on a
test VM, in the desktop session. Pure parts are tested in perf-scoreboard-test/.

Exit codes: 0 all within budget; 1 a measure is over budget; 2 an internal error (nothing appended)."""
import json, os, re, subprocess, sys, time, statistics
from datetime import datetime, timezone

# ---- one table: the apps whose windows are timed. app_id is the program name (boot.rs window_app_id).
APP_WINDOWS = {"terminal": "yantrik-terminal", "notes": "yantrik-notes"}   # name -> app_id == binary
SHELL_SCREENS = ["files", "settings"]          # screens of the shell, not processes
KNOWN_BUDGETS = {"launch_app_ms", "launch_screen_ms", "idle_cpu_pct", "transition_ms", "boot_ms", "idle_rss_mb"}
# Where the shell's log may be: PERF_SHELL_LOG, the installed path, then yantrik-session's fallback
# when /opt/yantrik/logs is not writable.
def shell_log_candidates(env=os.environ):
    state = env.get("XDG_STATE_HOME") or os.path.expanduser("~/.local/state")
    return [p for p in (env.get("PERF_SHELL_LOG"), "/opt/yantrik/logs/yantrik-os.log",
                        os.path.join(state, "yantrik", "yantrik-os.log")) if p]
BOOT_WINDOW_S = 600       # a shell-ready later than this after boot is a restart, not the boot
ANSI = re.compile(r"\x1b\[[0-9;]*m")

# ---------------------------------------------------------------- parsing
def parse_boot_ms(log_text, btime):
    """(boot_ms, reason). Boot time is the FIRST `shell-ready` line stamped at or after the machine's
    boot (`btime`, /proc/stat, epoch seconds) minus btime, and only when that is within
    BOOT_WINDOW_S of boot; a later first line means the shell was restarted (a deploy) and the figure
    would measure the gap, so it is None with the reason. Lines before btime (earlier boots, the log
    is appended across restarts) are ignored. `shell-ready` is the shell's first event-loop pass after
    the window is shown, not a presented frame. Lines start with a UTC ISO timestamp (tracing's
    default); ANSI colour is removed."""
    for line in log_text.splitlines():
        line = ANSI.sub("", line).strip()
        m = re.match(r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?)Z?\s+.*\bshell-ready\b", line)
        if not m:
            continue
        t = datetime.fromisoformat(m.group(1)).replace(tzinfo=timezone.utc).timestamp()
        if t < btime:
            continue
        if t - btime > BOOT_WINDOW_S:
            return None, "boot: the shell was restarted since boot; reboot to measure"
        return round((t - btime) * 1000), None
    return None, "boot: no shell-ready line since this boot (shell predates #1600?)"

def btime_of(stat_text):
    for line in stat_text.splitlines():
        if line.startswith("btime "):
            return int(line.split()[1])
    raise ValueError("no btime in /proc/stat")

def parse_stat(text):
    """(comm, ticks, starttime) from a /proc/<pid>/stat line. Fields are counted after the LAST ')'
    because comm may hold spaces and parentheses."""
    i = text.rindex(")")
    comm = text[text.index("(") + 1:i]
    f = text[i + 2:].split()          # f[0] is field 3 (state)
    return comm, int(f[11]) + int(f[12]), int(f[19])

def median(xs):
    return statistics.median(xs) if xs else None

def screen_of(describe):
    """The first `screen` value in a `yos describe shell --json` document, however deep."""
    if isinstance(describe, dict):
        if isinstance(describe.get("screen"), str):
            return describe["screen"]
        for v in describe.values():
            r = screen_of(v)
            if r:
                return r
    elif isinstance(describe, list):
        for v in describe:
            r = screen_of(v)
            if r:
                return r
    return None

def build_id(read=lambda p: open(p).read()):
    """The `version=` value of /opt/yantrik/BUILD, else of /opt/yantrik/VERSION (or its first line
    when it has no such key), else `unknown`."""
    for p in ("/opt/yantrik/BUILD", "/opt/yantrik/VERSION"):
        try:
            text = read(p)
        except OSError:
            continue
        for line in text.splitlines():
            k, sep, v = line.partition("=")
            if sep and k.strip() == "version" and v.strip():
                return v.strip().strip("\"'")
        first = text.strip().splitlines()[0].strip() if text.strip() else ""
        if first and "=" not in first:
            return first
    return "unknown"

# ---------------------------------------------------------------- idle CPU and memory
def wanted(comm, pid, skip):
    return pid not in skip and (comm == "labwc" or comm.startswith("yantrik-"))

def snapshot(proc="/proc", skip=()):
    """{pid: (ticks, starttime, rss_kb)} for the shell, compositor and yantrik-* processes, by process
    NAME (comm), never by command line, and never this script or its parents."""
    out = {}
    for d in os.listdir(proc):
        if not d.isdigit() or int(d) in skip:
            continue
        try:
            comm, ticks, start = parse_stat(open(f"{proc}/{d}/stat").read())
            if not wanted(comm, int(d), skip):
                continue
            rss = 0
            for l in open(f"{proc}/{d}/status"):
                if l.startswith("VmRSS:"):
                    rss = int(l.split()[1])
            out[int(d)] = (ticks, start, rss)
        except (OSError, ValueError, IndexError):
            continue
    return out

def idle_numbers(before, after, seconds, clk_tck=100):
    """CPU percent of one core, over processes alive at both ends (same pid and start time), and the
    RSS of those at the end, in MB."""
    both = [p for p in before if p in after and before[p][1] == after[p][1]]
    ticks = sum(after[p][0] - before[p][0] for p in both)
    return round(100.0 * ticks / clk_tck / seconds, 3), round(sum(after[p][2] for p in both) / 1024), len(both)

def ancestors():
    pids, p = {os.getpid()}, os.getppid()
    while p > 1:
        pids.add(p)
        try:
            p = int(open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()[1])
        except (OSError, ValueError, IndexError):
            break
    return pids

# ---------------------------------------------------------------- budgets
def parse_budgets(text):
    out = {}
    for line in text.splitlines():
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        k, _, v = [p.strip() for p in line.partition("=")]
        out[k] = None if v == "record" else float(v)
    return out

def unknown_budget_keys(budgets):
    return sorted(set(budgets) - KNOWN_BUDGETS)

def check(result, budgets):
    """Failure strings naming measure, number and budget. Missing or skipped values never fail."""
    fails = []
    def over(label, v, budget):
        if budget is not None and v is not None and v > budget:
            fails.append(f"{label}: {v} over budget {budget:g}")
    kinds = result.get("launch_kind") or {}
    for name, v in (result.get("launch_ms") or {}).items():
        key = "launch_screen_ms" if kinds.get(name) == "shell-screen" else "launch_app_ms"
        over(f"{key}[{name}]", v, budgets.get(key))
    over("idle_cpu_pct", result.get("idle_cpu_pct"), budgets.get("idle_cpu_pct"))
    over("transition_ms", result.get("transition_worst_frame_ms"), budgets.get("transition_ms"))
    return fails

def explain_nulls(result):
    """Every measure that came back null has a line in `skipped` saying why; one that has none gets
    a generic line, so a null is never silent."""
    said = " ".join(result["skipped"])
    for name, v in result["launch_ms"].items():
        if v is None and f"launch {name}" not in said:
            result["skipped"].append(f"launch {name}: no run produced a time (no reason recorded)")
    if result.get("boot_ms") is None and "boot:" not in said:
        result["skipped"].append("boot: no figure (no reason recorded)")

def validate(result):
    """Round-trips through json (NaN/inf refused) and checks the shape; returns the line to append."""
    line = json.dumps(result, allow_nan=False, sort_keys=True)
    back = json.loads(line)
    for k in ("ts", "build", "launch_ms", "idle_cpu_pct", "skipped"):
        if k not in back:
            raise ValueError(f"result lacks {k}")
    return line

# ---------------------------------------------------------------- measuring (VM only; not unit-tested)
def sh(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, **kw)

def have_window(app_id):
    return sh(["wlrctl", "toplevel", "find", f"app_id:{app_id}"]).returncode == 0

def wait_for(cond, secs, step=0.01):
    end = time.monotonic() + secs
    while time.monotonic() < end:
        if cond():
            return True
        time.sleep(step)
    return False

def current_screen(yos):
    r = sh(yos + ["describe", "shell", "--json"])
    try:
        return screen_of(json.loads(r.stdout))
    except ValueError:
        return None

def launch_app_window(name, app_id, runs, skipped):
    samples = []
    for _ in range(runs):
        if not wait_for(lambda: not have_window(app_id), 5):
            skipped.append(f"launch {name}: a window with app_id {app_id} already exists"); break
        t0 = time.monotonic()
        proc = subprocess.Popen([app_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if wait_for(lambda: have_window(app_id), 10):
            samples.append(round((time.monotonic() - t0) * 1000))
        proc.terminate()
        try: proc.wait(5)
        except subprocess.TimeoutExpired: proc.kill()
        if have_window(app_id):                     # the launcher exited or handed off; close the window itself
            sh(["wlrctl", "toplevel", "close", f"app_id:{app_id}"])
        if not wait_for(lambda: not have_window(app_id), 5):
            skipped.append(f"launch {name}: window did not go away after a run"); break
    return median(samples) if samples else None

def launch_shell_screen(name, yos, runs, skipped):
    samples, last_seen, act_err = [], None, None
    def go(screen):
        r = sh(yos + ["act", "shell", "show_screen", f"screen={screen}"])
        return r if r.returncode else None            # None when the act succeeded
    for _ in range(runs):
        bad = go("desktop")
        if bad:
            act_err = f"show_screen desktop exit {bad.returncode}: {(bad.stdout + bad.stderr).strip()[:200]}"; break
        if not wait_for(lambda: current_screen(yos) == "desktop", 5, 0.05):
            skipped.append(f"launch {name}: describe never reported the desktop (last: {current_screen(yos)!r})"); break
        t0 = time.monotonic()
        bad = go(name)
        if bad:
            act_err = f"show_screen {name} exit {bad.returncode}: {(bad.stdout + bad.stderr).strip()[:200]}"; break
        def seen():
            nonlocal last_seen
            last_seen = current_screen(yos)
            return last_seen == name
        if wait_for(seen, 10, 0.0):
            samples.append(round((time.monotonic() - t0) * 1000))
        else:
            skipped.append(f"launch {name}: describe shell reported {last_seen!r} 10 s after show_screen screen={name}"); break
    if act_err:
        skipped.append(f"launch {name}: {act_err}")
    go("desktop")
    return median(samples) if samples else None

def run(history, budgets_path, idle_secs, runs):
    skipped, yos = [], os.environ.get("PERF_YOS", "yos").split()
    budgets = parse_budgets(open(budgets_path).read())
    for k in unknown_budget_keys(budgets):
        print(f"warning: budget key {k!r} names no measure", file=sys.stderr)
    boot = None
    for path in shell_log_candidates():
        try:
            text = open(path).read()
        except OSError:
            continue
        boot, why = parse_boot_ms(text, btime_of(open("/proc/stat").read()))
        if why:
            skipped.append(why)
        break
    else:
        skipped.append("boot: cannot read the shell log (" + ", ".join(shell_log_candidates()) + ")")
    launch, kinds = {}, {}
    if sh(["which", "wlrctl"]).returncode == 0:
        for name, app_id in APP_WINDOWS.items():
            launch[name], kinds[name] = launch_app_window(name, app_id, runs, skipped), "app-window"
    else:
        skipped.append("launch (app windows): wlrctl not installed")
    for name in SHELL_SCREENS:
        launch[name], kinds[name] = launch_shell_screen(name, yos, runs, skipped), "shell-screen"
    time.sleep(2)                                   # let the launches settle before the idle window
    skip = ancestors()
    before = snapshot(skip=skip); time.sleep(idle_secs); after = snapshot(skip=skip)
    cpu, rss, n = idle_numbers(before, after, idle_secs)
    skipped.append("transition_worst_frame_ms: labwc debug lines from #1597 not landed")
    result = {"ts": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"), "build": build_id(),
              "boot_ms": boot, "launch_ms": launch, "launch_kind": kinds, "idle_cpu_pct": cpu,
              "idle_rss_mb": rss, "idle_processes": n, "transition_worst_frame_ms": None, "skipped": skipped}
    explain_nulls(result)
    line = validate(result)
    os.makedirs(os.path.dirname(history), exist_ok=True)
    with open(history, "a") as f:
        f.write(line + "\n")
    print(line)
    fails = check(result, budgets)
    for f in fails:
        print("OVER BUDGET " + f, file=sys.stderr)
    return 1 if fails else 0

def main(argv):
    try:
        if argv[1] == "run":
            return run(os.environ.get("PERF_HISTORY", os.path.expanduser("~/.local/state/yantrik/perf-history.jsonl")),
                       os.environ["PERF_BUDGETS"], int(os.environ.get("IDLE_SECS", "60")), int(os.environ.get("RUNS", "5")))
        if argv[1] == "check":
            res = json.load(open(argv[2])); bud = parse_budgets(open(argv[3]).read())
            for k in unknown_budget_keys(bud):
                print(f"warning: budget key {k!r} names no measure", file=sys.stderr)
            fails = check(res, bud)
            for f in fails:
                print("OVER BUDGET " + f, file=sys.stderr)
            return 1 if fails else 0
        raise ValueError("usage: perf_scoreboard.py run | check RESULT.json BUDGETS")
    except Exception as e:                           # an internal error is not a regression
        print(f"perf-scoreboard: internal error: {type(e).__name__}: {e}", file=sys.stderr)
        return 2

if __name__ == "__main__":
    sys.exit(main(sys.argv))
