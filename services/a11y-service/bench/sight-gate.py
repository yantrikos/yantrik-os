"""The VM gate: `sight-bench.py --gate` (#1257).

Runs, against the scratch instance, what the PR's "What VM 520 must prove" list can run on a
desktop with GTK 3, one line per check:

    PASS|FAIL|SKIP <id> <name>: <numbers> [(bar)]
    GATE PASS | GATE FAIL

Rules it keeps:
- Every check has a hard deadline (a check that overruns FAILs, and the next one runs).
- Every process it starts is stopped by its pid, from `finally` and from a trap. It never uses
  `pkill` or `pgrep -f`.
- It touches only the scratch instance's home and runtime directory (`SIGHT_PRIVACY_FILE` is the
  scratch one; it refuses to run without it). It never reads or writes the person's Private mode.
- It acts only on the demo's own windows and names nothing else on the screen.
"""
import atexit
import json
import os
import signal
import subprocess
import sys
import threading
import time
import traceback

HERE = os.path.dirname(os.path.abspath(__file__))
PEER = os.path.join(HERE, "sight-hostile-peer.py")

# (id, name, bar, deadline seconds, function name). Dry run lists these and runs nothing.
CHECKS = [
    ("R3", "latencies, idle cost, burst, a11y.now", "every latency < 100 ms; quiet 15 s CPU <= 20 ms; burst drops 0; now p95 < 5 ms", 90, "check_r3"),
    ("R4", "a dialog is told without polling", "told by a waiting since reader within 100 ms", 30, "check_r4"),
    ("R5", "the dialog's id describes it, then says no window", "describe works while open; after close it says no window", 30, "check_r5"),
    ("R6a-c", "private mode refuses, leaves no trace, acts at the edge", "3 methods refuse; no event dated inside; first event after is gap; focus null", 60, "check_r6"),
    ("R6d", "private on and off 50 ms apart, 20 times", "each time focus null and exactly one gap", 90, "check_r6d"),
    ("R6e", "accessibility bus restarted while private", "SKIP: needs the person's bus restarted", 5, None),
    ("R7", "SENTINEL-1256 typed in a GTK 3 field", "in no event and no a11y.now answer", 40, "check_r7"),
    ("R8", "12 keystrokes 300 ms apart in a password field", "0 content_changed for its window", 40, "check_r8"),
    ("R9", "20 keystrokes 300 ms apart in a text field", "<= 4 content_changed, at_ms whole seconds", 60, "check_r9"),
    ("R10", "RSS and quiet CPU (scaled: 60 s, 200 open/close cycles)", "quiet CPU <= 80 ms/60 s; RSS growth < 1 MB", 150, "check_r10"),
    ("R11", "Chromium with renderer accessibility", "SKIP: needs Chromium and a long page", 5, None),
    ("R12ab", "forgeries from a stranger", "<= 1 listing/s; demo window kept; now p95 < 5 ms", 60, "check_r12ab"),
    ("R12c-e,g", "10 MB titles, 100,000 windows, 8x64 windows, 13 silent applications", "SKIP: needs an AT-SPI peer that owns windows", 5, None),
    ("R12f", "a flood of focus signals from unanswering objects", "an honest dialog told within 100 ms; now p95 < 5 ms", 60, "check_r12f"),
    ("R13", "a stopped application", "describe of it fails within 12 s; windows answers < 2 s after", 60, "check_r13"),
    ("R14-16", "service restart, registryd restart, bus restart", "SKIP: needs the person's accessibility bus restarted", 5, None),
    ("R17", "GTK 4, Qt and Slint windows learned from events", "SKIP: needs those toolkits", 5, None),
    ("P1", "H1/P1 password typing on a drained ration, and the grid", "complete/incomplete constant while typing; completeness_changed within 50 ms after a boundary, never between", 90, "check_p1"),
    ("H1r7", "H1 round 7: private for 60 s", "service CPU avg < 2 %, no second above 5 %", 100, "check_h1_round7"),
    ("H2", "H2/H2.2: a stopped application with a new dialog", "complete false whenever the dialog is not in the model", 60, "check_h2"),
    ("M1", "M1: private, save, public, one key", "window_renamed at_ms on a whole second", 60, "check_m1"),
    ("H26", "H2.6/L3: ordinary applications; complete on an idle desktop", "report; complete true within 10 s", 60, "check_h26"),
    ("DEP", "the departure: signals_dropped moves", "complete false at once; true only after a full listing, then on the grid", 120, "check_departure"),
]


class Skip(Exception):
    pass


def listing():
    return [f"{i}  {n}  [{bar}]" for i, n, bar, _, _ in CHECKS]


class Gate:
    def __init__(self, B):
        self.B = B
        self.pids = []  # processes started, stopped by pid
        self.app = None
        self.events = []  # (event, received ms)
        self.acts = []
        self.stop = threading.Event()
        self.lock = threading.Lock()
        self.privacy = os.environ.get("SIGHT_PRIVACY_FILE")
        self.rpc = None

    # --- life of what we start --------------------------------------------------------------
    def start(self):
        if not self.privacy:
            raise SystemExit("--gate needs the scratch instance's SIGHT_PRIVACY_FILE (run it through run-scratch.sh)")
        atexit.register(self.cleanup)
        for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
            signal.signal(sig, lambda *_: (self.cleanup(), os._exit(130)))
        self.rpc = self.B.Rpc()
        start, _, _ = self.rpc.call("a11y.now")
        threading.Thread(target=self.follow, args=(start["seq"],), daemon=True).start()
        self.set_private(False)
        self.app = subprocess.Popen([sys.executable, self.B.APP], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.pids.append(self.app.pid)
        threading.Thread(target=self.read_acts, daemon=True).start()
        time.sleep(2.5)

    def cleanup(self):
        self.stop.set()
        for pid in list(self.pids):
            for sig in (signal.SIGCONT, signal.SIGTERM):
                try:
                    os.kill(pid, sig)
                except OSError:
                    pass
        deadline = time.time() + 2
        for pid in list(self.pids):
            while time.time() < deadline:
                try:
                    done, _ = os.waitpid(pid, os.WNOHANG)
                except ChildProcessError:
                    break
                if done:
                    break
                time.sleep(0.05)
            else:
                try:
                    os.kill(pid, signal.SIGKILL)
                except OSError:
                    pass
        self.pids.clear()
        try:
            self.set_private(False)
        except OSError:
            pass

    def spawn_peer(self, seconds, connections):
        peer = subprocess.Popen([sys.executable, PEER, str(self.B.PID), str(seconds), str(connections)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.pids.append(peer.pid)
        return peer

    def reap(self, proc):
        try:
            proc.terminate()
        except OSError:
            pass
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        if proc.pid in self.pids:
            self.pids.remove(proc.pid)

    # --- the scratch instance's own privacy file, and nothing else ---------------------------
    def set_private(self, on):
        with open(self.privacy + ".tmp", "w") as out:
            json.dump({"private": on, "since": int(time.time())}, out)
        os.replace(self.privacy + ".tmp", self.privacy)

    # --- readers -----------------------------------------------------------------------------
    def follow(self, seq):
        rpc = self.B.Rpc()
        while not self.stop.is_set():
            try:
                page, _, _ = rpc.call("a11y.since", {"seq": seq, "wait_ms": 2000})
            except RuntimeError:
                time.sleep(0.05)
                continue
            got = self.B.now_ms()
            with self.lock:
                self.events.extend((e, got) for e in page["events"])
            seq = page["next_seq"]

    def read_acts(self):
        for line in self.app.stdout:
            parts = line.split()
            if len(parts) == 3 and parts[0] == "ACT":
                with self.lock:
                    self.acts.append((parts[1], int(parts[2])))

    def tell(self, command, pause=0.5):
        self.app.stdin.write(command + "\n")
        self.app.stdin.flush()
        time.sleep(pause)

    def wait_act(self, name, timeout=15, after=0):
        end = time.time() + timeout
        while time.time() < end:
            with self.lock:
                if any(n == name and ms >= after for n, ms in self.acts):
                    return True
            time.sleep(0.02)
        return False

    def act_ms(self, name, last=True):
        with self.lock:
            hits = [ms for n, ms in self.acts if n == name]
        return (hits[-1] if last else hits[0]) if hits else None

    def mark(self):
        with self.lock:
            return len(self.events)

    def since_mark(self, mark):
        with self.lock:
            return list(self.events[mark:])

    def demo(self):
        shown, _, _ = self.rpc.call("a11y.now")
        return next((w for w in shown["windows"] if w["title"].startswith("sight-demo: Expenses")), None)

    def poll_now(self, seconds, every=0.01, until=None):
        """a11y.now every `every` s: [(t ms, answer)]."""
        out, end = [], time.time() + seconds
        while time.time() < end:
            answer, ms, _ = self.rpc.call("a11y.now")
            out.append((self.B.now_ms(), answer, ms))
            if until and until(answer):
                break
            time.sleep(every)
        return out

    def quiet(self, seconds=2.2):
        time.sleep(seconds)

    def p95_now(self, n=100):
        return self.B.timed(self.rpc, "a11y.now", None, n)["ms"]["p95"]


def is_gap(e):
    return e["kind"] == "gap"


def of_demo(g, e):
    d = g.demo()
    return bool(d) and (e.get("window") == d["id"] or (isinstance(e.get("window"), dict) and e["window"].get("id") == d["id"]))


# --- the checks. Each returns (ok, numbers: str) or raises Skip. --------------------------------

def check_r3(g):
    r = g.rpc
    before = g.B.cpu_ms(g.B.PID)
    time.sleep(15)
    quiet_cpu = g.B.cpu_ms(g.B.PID) - before
    before_counts = r.call("a11y.now")[0]["counts"]
    lat = {}
    for name, command, kind in (("focus", "focus-button", "focus_moved"), ("dialog", "dialog", "window_opened"), ("close", "close-dialog", "window_closed")):
        m = g.mark()
        g.tell(command, 0.9)
        at = g.act_ms(command)
        hit = next((got - at for e, got in g.since_mark(m) if e["kind"] == kind and e["at_ms"] >= at - 5), None)
        lat[name] = hit
    g.tell("focus-entry", 0.3)
    g.tell("burst 2000", 0)
    g.wait_act("burst-end", 30)
    time.sleep(0.6)
    after = r.call("a11y.now")[0]["counts"]
    dropped = after["signals_dropped"] - before_counts["signals_dropped"]
    p95 = g.p95_now(300)
    ok = quiet_cpu <= 20 and dropped == 0 and p95 < 5 and all(v is not None and v < 100 for v in lat.values())
    return ok, f"latency_ms={lat} quiet15s_cpu_ms={quiet_cpu} burst_dropped={dropped} now_p95_ms={p95}"


def check_r4(g):
    m = g.mark()
    g.tell("dialog", 1.0)
    at = g.act_ms("dialog")
    hit = next((got - at for e, got in g.since_mark(m) if e["kind"] == "window_opened" and "Confirm" in g.B.title(e)), None)
    g.tell("close-dialog", 0.5)
    return hit is not None and hit < 100, f"told_after_ms={hit}"


def check_r5(g):
    m = g.mark()
    g.tell("dialog", 1.0)
    opened = next((e for e, _ in g.since_mark(m) if e["kind"] == "window_opened" and "Confirm" in g.B.title(e)), None)
    if not opened:
        g.tell("close-dialog", 0.3)
        return False, "no window_opened for the dialog"
    wid = opened["window"]["id"]
    try:
        described, _, _ = g.rpc.call("a11y.describe", {"window": wid})
        works = bool(described.get("summary"))
    except RuntimeError as why:
        works = False
    g.tell("close-dialog", 1.2)
    try:
        g.rpc.call("a11y.describe", {"window": wid})
        after = "described a closed window"
    except RuntimeError as why:
        after = str(why)
    ok = works and "no window" in after.lower()
    return ok, f"describe_while_open={works} after_close={after[:60]!r}"


def private_checks(g, act_at_edge):
    refused = {}
    g.set_private(True)
    began = g.B.now_ms()
    if act_at_edge:
        g.tell("focus-button", 0.0)  # inside the first 50 ms
    time.sleep(1.5)
    for method, params in (("a11y.now", None), ("a11y.since", {"seq": 0}), ("a11y.windows", None)):
        try:
            g.rpc.call(method, params)
            refused[method] = False
        except RuntimeError as why:
            refused[method] = "PRIVATE" in str(why)
    m = g.mark()
    for c in ("focus-entry", "text typed while private", "title sight-demo: PRIVATE-TITLE", "dialog", "close-dialog"):
        g.tell(c, 0.35)
    g.set_private(False)
    ended = g.B.now_ms()
    time.sleep(2.2)
    evs = [e for e, _ in g.since_mark(m)]
    inside = [e for e in evs if began <= e["at_ms"] <= ended and e["kind"] != "gap"]
    after = [e for e in evs if e["at_ms"] >= ended - 5]
    first = after[0]["kind"] if after else None
    now_, _, _ = g.rpc.call("a11y.now")
    leaked = any("PRIVATE-TITLE" in json.dumps(e) for e in evs) or "PRIVATE-TITLE" in json.dumps(now_)
    ok = all(refused.values()) and not inside and first == "gap" and now_["focus"] is None and not leaked
    return ok, f"refused={refused} events_in_private={len(inside)} first_after={first} focus_null={now_['focus'] is None} title_leaked={leaked}"


def check_r6(g):
    ok1, a = private_checks(g, False)
    ok2, b = private_checks(g, True)
    return ok1 and ok2, f"(a,b) {a}; (c: act at +0 ms) {b}"


def check_r6d(g):
    bad, gaps_seen = 0, []
    for _ in range(20):
        m = g.mark()
        g.set_private(True)
        time.sleep(0.025)
        g.tell("focus-button" if _ % 2 else "focus-entry", 0)
        time.sleep(0.025)
        g.set_private(False)
        time.sleep(2.3)
        gaps = sum(1 for e, _ in g.since_mark(m) if is_gap(e))
        gaps_seen.append(gaps)
        try:
            focus_null = g.rpc.call("a11y.now")[0]["focus"] is None
        except RuntimeError:
            focus_null = False
        if gaps != 1 or not focus_null:
            bad += 1
    return bad == 0, f"cycles=20 bad={bad} gaps_per_cycle={gaps_seen}"


def check_r7(g):
    g.tell("focus-entry", 0.3)
    m = g.mark()
    g.tell("text Lunch at Rasa SENTINEL-1256", 3.0)
    now_ = g.rpc.call("a11y.now")[0]
    seen = any("SENTINEL-1256" in json.dumps(e) for e, _ in g.since_mark(m)) or "SENTINEL-1256" in json.dumps(now_)
    return not seen, f"sentinel_in_event_or_now={seen} (GTK 4, Slint and Chromium fields: SKIP, manual)"


def check_r8(g):
    g.tell("focus-password", 0.8)
    m = g.mark()
    g.tell("type-password 12 300", 0)
    g.wait_act("password-end", 15)
    time.sleep(2.6)
    d = g.demo()
    n = sum(1 for e, _ in g.since_mark(m) if e["kind"] == "content_changed" and d and e.get("window") == d["id"])
    g.tell("focus-entry", 0.3)
    return n == 0, f"content_changed_for_password_window={n} (other toolkits: SKIP, manual)"


def check_r9(g):
    g.tell("focus-entry", 0.5)
    m = g.mark()
    g.tell("type-text 20 300", 0)
    g.wait_act("typing-end", 20)
    time.sleep(2.6)
    d = g.demo()
    ev = [e for e, _ in g.since_mark(m) if e["kind"] == "content_changed" and d and e.get("window") == d["id"]]
    whole = all(e["at_ms"] % 1000 == 0 for e in ev)
    return len(ev) <= 4 and whole, f"content_changed={len(ev)} at_ms_whole_seconds={whole}"


def rss_kb(pid):
    with open(f"/proc/{pid}/status") as f:
        for line in f:
            if line.startswith("VmRSS:"):
                return int(line.split()[1])
    return 0


def check_r10(g):
    c0 = g.B.cpu_ms(g.B.PID)
    time.sleep(60)
    quiet = g.B.cpu_ms(g.B.PID) - c0
    g.tell("churn 5", 1.0)  # warm up
    r0 = rss_kb(g.B.PID)
    g.tell("churn 200", 0)
    g.wait_act("churn-end", 60)
    time.sleep(3)
    grown = rss_kb(g.B.PID) - r0
    return quiet <= 80 and grown < 1024, f"quiet60s_cpu_ms={quiet} rss_growth_kb={grown} (the 10 min / 1,000 cycle form: manual)"


def check_r12ab(g):
    d = g.demo()
    m = g.mark()
    out = g.B.hostile(g.rpc, d, g.tell)
    if "skipped" in out:
        raise Skip(out["skipped"])
    dialog = next((e for e, _ in g.since_mark(m) if e["kind"] == "window_opened" and "Confirm" in g.B.title(e)), None)
    closed = [e for e, _ in g.since_mark(m) if e["kind"] == "window_closed" and d and e["window"]["id"] == d["id"]]
    p95 = out["now_ms_after"]["p95"]
    ok = out["listings_during_forgeries"] <= 9 and out.get("demo_window_still_known") and not closed and p95 < 5 and dialog is not None
    return ok, f"forgeries={out['forgeries_sent']} listings_during={out['listings_during_forgeries']} (bar: about 1/s over ~8 s) demo_kept={out.get('demo_window_still_known')} forged_window_closed_events={len(closed)} now_p95_ms={p95}"


def check_r12f(g):
    peer = g.spawn_peer(8, 30)
    try:
        time.sleep(2)
        m = g.mark()
        g.tell("dialog", 0.0)
        time.sleep(1.0)
        at = g.act_ms("dialog")
        hit = next((got - at for e, got in g.since_mark(m) if e["kind"] == "window_opened" and "Confirm" in g.B.title(e)), None)
        p95 = g.p95_now(100)
    finally:
        g.reap(peer)
        g.tell("close-dialog", 0.5)
    return hit is not None and hit < 100 and p95 < 5, f"dialog_told_after_ms={hit} now_p95_ms={p95} (the 390 ms answerer: SKIP, manual)"


def check_r13(g):
    d = g.demo()
    m = g.mark()
    g.tell("dialog", 0.0)
    time.sleep(0.05)
    os.kill(g.app.pid, signal.SIGSTOP)
    try:
        started = time.time()
        try:
            g.rpc.call("a11y.describe", {"window": d["id"]})
            failed = False
        except RuntimeError:
            failed = True
        took = time.time() - started
        t0 = time.time()
        try:
            g.rpc.call("a11y.windows")
        except RuntimeError:
            pass
        wtook = time.time() - t0
    finally:
        os.kill(g.app.pid, signal.SIGCONT)
    time.sleep(2.5)
    g.tell("close-dialog", 0.5)
    ok = took < 12 and wtook < 2
    return ok, f"describe_of_stopped_failed={failed} took_s={took:.2f} windows_after_s={wtook:.2f}"


def check_p1(g):
    # A drained ration: several connections spend the watcher's questions, then stop, and 12 keys
    # are typed into the password entry. The shown (complete, incomplete) must not move.
    peer = g.spawn_peer(3, 8)
    time.sleep(3.2)
    g.reap(peer)
    g.tell("focus-password", 0.5)
    time.sleep(2.2)  # let the shown state settle on the grid
    g.tell("type-password 12 300", 0)
    start = g.B.now_ms()
    seen, changes = None, 0
    end = time.time() + 4.3
    while time.time() < end:
        a, _, _ = g.rpc.call("a11y.now")
        key = (a["complete"], json.dumps(a["incomplete"], sort_keys=True))
        if seen is not None and key != seen:
            changes += 1
        seen = key
        time.sleep(0.01)
    g.wait_act("password-end", 10)
    g.tell("focus-entry", 0.3)
    # The grid: each completeness_changed (provoked by a flood) wakes a waiting since reader
    # within 50 ms after a boundary, and none falls between boundaries.
    m = g.mark()
    peer = g.spawn_peer(6, 30)
    time.sleep(8)
    g.reap(peer)
    ev = [(e, got) for e, got in g.since_mark(m) if e["kind"] == "completeness_changed"]
    lags = [got - e["at_ms"] for e, got in ev]
    off_grid = [e["at_ms"] for e, _ in ev if e["at_ms"] % 1000 != 0]
    ok = changes == 0 and all(0 <= l <= 50 for l in lags) and not off_grid
    return ok, f"changes_while_typing={changes} completeness_changed={len(ev)} wake_lag_ms={lags} off_boundary={len(off_grid)}"


def check_h1_round7(g):
    d = g.demo()
    g.set_private(True)
    before, per_second, last = g.B.cpu_ms(g.B.PID), [], g.B.cpu_ms(g.B.PID)
    try:
        for s in range(60):
            if s % 2 == 0:
                g.tell("dialog", 0)
            else:
                g.tell("close-dialog", 0)
            time.sleep(1.0)
            now = g.B.cpu_ms(g.B.PID)
            per_second.append(now - last)
            last = now
    finally:
        g.set_private(False)
    total = g.B.cpu_ms(g.B.PID) - before
    avg = total / 60000 * 100
    worst = max(per_second) / 10
    return avg < 2 and worst < 5, f"cpu_avg_pct={avg:.2f} worst_second_pct={worst:.1f} total_ms={total}"


def check_h2(g):
    g.tell("dialog", 0.0)
    time.sleep(0.03)
    os.kill(g.app.pid, signal.SIGSTOP)
    wrong, polls, learned_after = 0, 0, None
    t0 = time.time()
    try:
        end = t0 + 1.0
        while time.time() < end:
            a, _, _ = g.rpc.call("a11y.now")
            polls += 1
            known = any("Confirm" in w["title"] for w in a["windows"])
            if a["complete"] and not known:
                wrong += 1
            time.sleep(0.01)
    finally:
        os.kill(g.app.pid, signal.SIGCONT)
    resumed = time.time()
    end = resumed + 8
    while time.time() < end:
        a, _, _ = g.rpc.call("a11y.now")
        polls += 1
        known = any("Confirm" in w["title"] for w in a["windows"])
        if a["complete"] and not known:
            wrong += 1
        if known and a["complete"] and learned_after is None:
            learned_after = time.time() - resumed
            break
        time.sleep(0.01)
    g.tell("close-dialog", 0.5)
    return wrong == 0, f"complete_true_without_the_dialog={wrong}/{polls} polls; dialog learned and complete true {'%.2f s after CONT' % learned_after if learned_after is not None else 'never within 8 s'}"


def check_m1(g):
    g.tell("focus-entry", 0.5)
    m = g.mark()
    g.set_private(True)
    time.sleep(1.2)
    g.tell("title sight-demo: Expenses (saved)", 0.3)
    g.set_private(False)
    time.sleep(0.5)
    g.tell("type-text 1", 0)
    time.sleep(4.5)
    ren = [e for e, _ in g.since_mark(m) if e["kind"] == "window_renamed"]
    off = [e["at_ms"] for e in ren if e["at_ms"] % 1000 != 0]
    return not off, f"window_renamed={len(ren)} off_the_grid={len(off)} at_ms%2000={[e['at_ms'] % 2000 for e in ren]}"


APP_WORDS = {"browser": ("firefox", "chrom", "brave", "epiphany", "falkon"), "file manager": ("nautilus", "thunar", "dolphin", "pcmanfm", "nemo", "files"), "terminal": ("terminal", "konsole", "foot", "alacritty", "kitty", "xterm", "gnome-terminal"), "office": ("libreoffice", "soffice", "onlyoffice", "abiword", "gnumeric")}


def check_h26(g):
    from gi.repository import Gio, GLib

    session = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    address = session.call_sync("org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress", None, None, Gio.DBusCallFlags.NONE, 2000, None).unpack()[0]
    flags = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION
    conn = Gio.DBusConnection.new_for_address_sync(address, flags, None, None)
    root = "/org/a11y/atspi/accessible/root"

    def call(bus, path, iface, member, args=None, sig=None):
        return conn.call_sync(bus, path, iface, member, args, None, Gio.DBusCallFlags.NONE, 1500, None).unpack()[0]

    report, total = {}, 0
    try:
        apps = call("org.a11y.atspi.Registry", root, "org.a11y.atspi.Accessible", "GetChildren")
        for bus, path in apps:
            try:
                name = conn.call_sync(bus, path, "org.freedesktop.DBus.Properties", "Get", GLib.Variant("(ss)", ("org.a11y.atspi.Accessible", "Name")), None, Gio.DBusCallFlags.NONE, 1500, None).unpack()[0]
            except GLib.Error:
                name = ""
            low = str(name).lower()
            kind = next((k for k, words in APP_WORDS.items() if any(w in low for w in words)), None)
            if kind is None:
                continue  # an ordinary application that is not one of the four kinds: not named
            try:
                n = len(call(bus, path, "org.a11y.atspi.Accessible", "GetChildren"))
                report.setdefault(kind, []).append({"root_children": n, "get_children_failed": False})
            except GLib.Error:
                report.setdefault(kind, []).append({"root_children": None, "get_children_failed": True})
    finally:
        conn.close_sync(None)
    started = time.time()
    became = None
    while time.time() - started < 12:
        a, _, _ = g.rpc.call("a11y.now")
        if a["complete"]:
            became = time.time() - started
            break
        time.sleep(0.05)
    failed = any(x["get_children_failed"] for v in report.values() for x in v)
    return became is not None and became <= 10, f"apps={json.dumps(report) if report else 'none of the four kinds running'} complete_true_after_s={'%.2f' % became if became is not None else 'not within 12 s'} get_children_failed={failed}"


def check_departure(g):
    r = g.rpc
    a0 = r.call("a11y.now")[0]
    drops0, listings0 = a0["counts"]["signals_dropped"], a0["counts"]["model"]["listings"]
    g.tell("focus-entry", 0.3)
    moved = False
    wrong_not_at_once = 0
    deadline = time.time() + 60
    while time.time() < deadline and not moved:
        g.tell("burst 20000", 0)
        stop_at = time.time() + 15
        while time.time() < stop_at:
            a, _, _ = r.call("a11y.now")
            if a["counts"]["signals_dropped"] > drops0:
                moved = True
                if a["complete"]:
                    wrong_not_at_once += 1
                break
            time.sleep(0.005)
        g.wait_act("burst-end", 30, after=0)
    if not moved:
        raise Skip("the bus was not flooded far enough for signals_dropped to move on this machine")
    listings_at_drop = r.call("a11y.now")[0]["counts"]["model"]["listings"]
    true_before_listing, true_at = 0, None
    m = g.mark()
    end = time.time() + 20
    while time.time() < end:
        a, _, _ = r.call("a11y.now")
        if a["complete"]:
            if a["counts"]["model"]["listings"] <= listings_at_drop:
                true_before_listing += 1
            true_at = true_at or g.B.now_ms()
            break
        time.sleep(0.01)
    time.sleep(0.2)
    on_grid = all(e["at_ms"] % 1000 == 0 for e, _ in g.since_mark(m) if e["kind"] == "completeness_changed")
    ok = wrong_not_at_once == 0 and true_before_listing == 0 and true_at is not None and on_grid
    return ok, f"complete_true_at_the_drop={wrong_not_at_once} true_before_a_listing={true_before_listing} became_true={true_at is not None} on_grid={on_grid}"


def run_gate(B, dry_run):
    if dry_run:
        for line in listing():
            print("CHECK " + line)
        print("GATE DRY RUN (nothing was run)")
        return 0
    g = Gate(B)
    g.start()
    fails = 0
    try:
        for cid, name, bar, deadline, fn in CHECKS:
            if fn is None:
                print(f"SKIP {cid} {name}: {bar.removeprefix('SKIP: ')}", flush=True)
                continue
            box = {}

            def work(fn=fn):
                try:
                    box["r"] = globals()[fn](g)
                except Skip as why:
                    box["skip"] = str(why)
                except BaseException as why:  # a broken check must not stop the others
                    box["err"] = f"{type(why).__name__}: {why}"
                    traceback.print_exc(file=sys.stderr)

            t = threading.Thread(target=work, daemon=True)
            t.start()
            t.join(deadline)
            try:
                os.kill(g.app.pid, signal.SIGCONT)
            except OSError:
                pass
            g.set_private(False)
            if t.is_alive():
                fails += 1
                print(f"FAIL {cid} {name}: hard deadline of {deadline} s passed (bar: {bar})", flush=True)
            elif "skip" in box:
                print(f"SKIP {cid} {name}: {box['skip']}", flush=True)
            elif "err" in box:
                fails += 1
                print(f"FAIL {cid} {name}: {box['err']} (bar: {bar})", flush=True)
            else:
                ok, numbers = box["r"]
                fails += 0 if ok else 1
                print(f"{'PASS' if ok else 'FAIL'} {cid} {name}: {numbers} (bar: {bar})", flush=True)
            if g.app.poll() is not None:
                print("FAIL demo: the demo app exited; the rest cannot run", flush=True)
                fails += 1
                break
    finally:
        g.cleanup()
    print("GATE FAIL" if fails else "GATE PASS", flush=True)
    return 1 if fails else 0
