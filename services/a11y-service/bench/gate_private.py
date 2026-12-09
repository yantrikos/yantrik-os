"""The gate's checks about a private time (#1257): R6, R6d, H1 of round 7, M1.

Called by `sight-gate.py` with its `Gate`; each returns (ok, evidence) or raises its `Skip`."""
import json
import time

from gate_common import Skip, is_gap, shape  # noqa: F401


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
    events_leaked = any("PRIVATE-TITLE" in json.dumps(e) for e in evs)
    # "Not promised": a title set in the private time and still current shows afterwards. A note.
    title_in_now = "PRIVATE-TITLE" in json.dumps(now_)
    ok = all(refused.values()) and not inside and first == "gap" and now_["focus"] is None and not events_leaked
    g.tell("title sight-demo: Expenses", 0.3)
    return ok, (
        f"refused={refused} private_ms=[{began % 100000}, {ended % 100000}] events_after={shape(evs)} "
        f"events_dated_inside={shape(inside)} first_after={first} focus_null={now_['focus'] is None} "
        f"title_in_an_event={events_leaked} (note, not promised: the present title in a11y.now afterwards={title_in_now})"
    )


def check_r6(g):
    ok1, a = private_checks(g, False)
    ok2, b = private_checks(g, True)
    return ok1 and ok2, f"(a,b) {a}; (c: act at +0 ms) {b}"


def check_r6d(g):
    # The promise: a private time that short, with nothing told in it, may be not seen at all.
    # So: nothing dated inside, the focus null afterwards, and at most one gap.
    bad, seen = 0, []
    for i in range(20):
        m = g.mark()
        g.set_private(True)
        began = g.B.now_ms()
        time.sleep(0.025)
        g.tell("focus-button" if i % 2 else "focus-entry", 0)
        time.sleep(0.025)
        g.set_private(False)
        ended = g.B.now_ms()
        time.sleep(2.3)
        evs = [e for e, _ in g.since_mark(m)]
        inside = [e for e in evs if began <= e["at_ms"] <= ended and not is_gap(e)]
        gaps = sum(1 for e in evs if is_gap(e))
        try:
            focus_null = g.rpc.call("a11y.now")[0]["focus"] is None
        except RuntimeError:
            focus_null = False
        seen.append(f"gaps={gaps},inside={shape(inside)}")
        if inside or gaps > 1 or not focus_null:
            bad += 1
    return bad == 0, f"cycles=20 bad={bad} {seen}"


def churn_cpu(g, seconds, private):
    """The service's CPU while the demo opens and closes a dialog every second: per second."""
    g.set_private(private)
    last, per_second = g.B.cpu_ms(g.B.PID), []
    try:
        for s in range(seconds):
            g.tell("dialog" if s % 2 == 0 else "close-dialog", 0)
            time.sleep(1.0)
            now = g.B.cpu_ms(g.B.PID)
            per_second.append(now - last)
            last = now
    finally:
        g.set_private(False)
        g.tell("close-dialog", 0.5)
    return per_second


def check_h1_round7(g):
    # What the service does while private is only what it must: read and drop the signals, learn
    # which windows exist (one question each), and let the grid points pass. That is the cost of
    # the same load in public minus what telling costs, so the bar is the same load not private
    # (a control run) plus a margin, and no second that spins.
    control = churn_cpu(g, 20, False)
    private = churn_cpu(g, 60, True)
    avg_p, avg_c = sum(private) / len(private) / 10, sum(control) / len(control) / 10
    worst = max(private) / 10
    ok = avg_p <= avg_c * 1.1 + 0.5 and worst < 10
    return ok, f"private: avg_pct={avg_p:.2f} worst_second_pct={worst:.1f} total_ms={sum(private)}; control (same load, not private, 20 s): avg_pct={avg_c:.2f} total_ms={sum(control)}"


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
    return not off, f"window_renamed={len(ren)} at={shape(ren)} off_the_grid={len(off)}"
