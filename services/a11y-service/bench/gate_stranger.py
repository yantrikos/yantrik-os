"""The gate's checks about strangers and stopped applications on the bus (#1257): R12, R13, H2, P1."""
import json
import os
import signal
import time

from gate_common import Skip, is_gap, shape  # noqa: F401


def check_r12ab(g):
    d = g.demo()
    if d is None:
        return False, f"the gate could not find the demo window before the forgeries (windows now: {[w['title'] for w in g.rpc.call('a11y.now')[0]['windows']]})"
    # The demo must be quiet: its own churn would spend its own share and delay its own dialog,
    # which is not what this check asks (#1257 round 9).
    g.wait_act_after("churn-start", "churn-end", 30)
    m = g.mark()
    out = g.B.hostile(g.rpc, d, g.tell)
    if "skipped" in out:
        raise Skip(out["skipped"])
    evs = [e for e, _ in g.since_mark(m)]
    dialog = next((e for e in evs if e["kind"] == "window_opened" and "Confirm" in g.B.title(e)), None)
    closed = [e for e in evs if e["kind"] == "window_closed" and e["window"]["id"] == d["id"]]
    # "Kept" is read after the model has settled: during `complete: false` the model is still
    # right about the windows it holds, but a reader is told to look, so wait for the grid.
    time.sleep(2.2)
    after = g.rpc.call("a11y.now")[0]
    kept = any(w["id"] == d["id"] for w in after["windows"])
    now_ids = [(w["id"], w["title"][:24]) for w in after["windows"] if w["pid"] == d["pid"]]
    p95 = out["now_ms_after"]["p95"]
    # When the dialog was told, relative to the first forgery's window of events, and whether it
    # was told after the flood: a dialog that closed before it was learned is never told.
    told_at = dialog["at_ms"] % 100000 if dialog else None
    ok = out["listings_during_forgeries"] <= 9 and kept and not closed and p95 < 5 and dialog is not None
    return ok, (
        f"forgeries={out['forgeries_sent']} forged_closes_of_the_demo={out.get('forged_closes_of_the_demo_window')} listings_during={out['listings_during_forgeries']} "
        f"(bar: about 1/s over ~8 s) demo_id={d['id']} demo_kept={kept} (the bench's own reading just after: {out.get('demo_window_still_known')}) "
        f"window_closed_for_the_demo={shape(closed)} window_closed_of_any={[(e['at_ms'] % 100000, e['window']['title'][:24]) for e in evs if e['kind'] == 'window_closed']} "
        f"dialog_told={'yes' if dialog else 'no'} dialog_told_at_ms={told_at} (the dialog is open about 0.8 s, after the 5 s of forgeries) events={shape(evs)} complete={after['complete']} demo_windows_in_model={now_ids} now_p95_ms={p95}"
    )


def check_r12f(g):
    # Under P3 a flood may delay a window; it may not leave `complete` true while it is delayed.
    peer = g.spawn_peer(8, 30)
    wrong, polls, known_at, m = 0, 0, None, g.mark()
    wrong_polls, last_listings = [], None
    try:
        time.sleep(2)
        # One answer is read for `complete` and for the dialog alike. Primed before the dialog
        # opens, so the first wrong poll has a "before" too: a first call under the flood can
        # itself take seconds.
        last_listings = g.rpc.call("a11y.now")[0]["counts"]["model"]["listings"]
        g.tell("dialog", 0.0)
        opened = g.act_ms("dialog")
        end = time.time() + 8.5
        while time.time() < end:
            at = g.B.now_ms()
            a, _, _ = g.rpc.call("a11y.now")
            answered = g.B.now_ms()
            polls += 1
            listings = a["counts"]["model"]["listings"]
            known = any("Confirm" in w["title"] for w in a["windows"])
            if known and known_at is None:
                known_at = g.B.now_ms() - opened
            if a["complete"] and not known:
                wrong += 1
                wrong_polls.append((at % 100000, answered % 100000, last_listings, listings))
            last_listings = listings
            time.sleep(0.01)
    finally:
        g.reap(peer)
    # The flood has stopped: the dialog must be told.
    stop = time.time() + 15
    while known_at is None and time.time() < stop:
        a, _, _ = g.rpc.call("a11y.now")
        if any("Confirm" in w["title"] for w in a["windows"]):
            known_at = g.B.now_ms() - opened
        time.sleep(0.05)
    told = next((e for e, _ in g.since_mark(m) if e["kind"] == "window_opened" and "Confirm" in g.B.title(e)), None)
    p95 = g.p95_now(100)
    g.tell("close-dialog", 0.5)
    ok = wrong == 0 and known_at is not None and told is not None and p95 < 5
    evidence = ""
    if wrong_polls:
        evs = [e for e, _ in g.since_mark(m)]
        first = next((e for e in evs if "Confirm" in g.B.title(e)), None)
        around = [f"{e['kind']}@{e['at_ms'] % 100000}={e.get('complete')}" for e in evs if e["kind"] == "completeness_changed"]
        evidence = (
            f"; WRONG POLLS (asked_ms, answered_ms, listings before, listings after)={wrong_polls} completeness_changed events={around} "
            f"demo_reported_the_dialog_at_ms={opened % 100000} first_event_for_it={shape([first]) if first else 'none'}"
        )
    return ok, f"complete_true_while_the_dialog_was_not_in_the_model={wrong}/{polls} polls; dialog in the model {known_at} ms after it opened; told={shape([told]) if told else 'never'} now_p95_ms={p95} (the 390 ms answerer: SKIP, manual){evidence}"


def check_r13(g):
    d = g.demo()
    if d is None:
        return False, f"the gate could not find the demo window (windows now: {[w['title'] for w in g.rpc.call('a11y.now')[0]['windows']]})"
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
