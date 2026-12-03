# a11y-service bench

Run against a **scratch instance** of the service (own runtime directory, own home, own
`SIGHT_PRIVACY_FILE`), beside the installed one. Nothing here changes the person's own Private
mode or settings, and nothing acts on a window that is not the demo's.

## Files

- `run-scratch.sh`: starts the scratch service, runs the bench, stops everything it started.
- `sight-bench.py`: the timing report, and the gate (`--gate`).
- `sight-gate.py`: the gate's harness and its first checks; `gate_private.py` (private time), `gate_stranger.py` (strangers and stopped applications) and `gate_common.py` (what they share). Optional, so H26 measures something: `foot` and a file manager (nautilus, thunar, pcmanfm, nemo) are started by pid with a scratch home; if neither is on the accessibility bus H26 prints SKIP. `wlrctl` makes the demo's window the active one so R3 can measure the focus; without it R3 says the focus was not measured.
- `sight-demo-app.py`: a GTK 3 demo window that does what it is told and says when.
- `sight-hostile-peer.py`: a small AT-SPI peer that floods the service under test (and only it)
  with focus signals from objects that never answer.

## The gate

Put the built `a11y-service` and the five files above in `$SIGHT_BENCH_DIR`
(default `$XDG_RUNTIME_DIR/sight-demo`), then:

    bench/run-scratch.sh a11y-service gate.json --gate      # exit code non-zero on any FAIL

or, with a scratch service already running, `sight-bench.py --gate <sock> <demo app> <service pid>`
with `SIGHT_PRIVACY_FILE` set to the scratch instance's file.
`sight-bench.py --gate --dry-run` lists the checks and runs none.

Output is one line per check, `PASS`, `FAIL` or `SKIP <why>`, with the measured numbers and the
bar, and at the end `GATE PASS` or `GATE FAIL`. Each check has a hard deadline. Every process it
starts is stopped by pid (from `finally` and from a signal trap); no `pkill`, no `pgrep -f`.

**Needs:** python3 with GTK 3 (`python3-gi`, `gir1.2-gtk-3.0`), a running session with the
accessibility bus (`at-spi2-core`), `wlrctl` (Wayland) for the timing report, and a compositor.
`gedit` is not needed: the demo has its own editor field. Chromium, GTK 4, Qt and Slint are
needed only for the manual items.

| Check | Bar | Automated |
|---|---|---|
| R3 | latencies < 100 ms, quiet 15 s CPU <= 20 ms, burst drops 0, `a11y.now` p95 < 5 ms | yes |
| R4, R5 | dialog told < 100 ms; describe works, then "no window" | yes |
| R6a-d | private refuses, no event inside, first after is `gap`, focus null; 20 fast cycles, one gap each | yes |
| R6e | restart the accessibility bus while private, then a `gap` | SKIP, manual |
| R7, R8 | sentinel in no event; 0 `content_changed` for a password window (GTK 3) | yes (GTK 3) |
| R9 | 20 keys 300 ms apart: <= 4 `content_changed`, whole seconds | yes |
| R10 | scaled: 60 s quiet CPU <= 80 ms, 200 open/close cycles, RSS growth < 1 MB | scaled; the 10 min / 1,000 cycle form is manual |
| R11 | Chromium, long page | SKIP, manual |
| R12ab, R12f | forgeries; flood of focus signals | yes |
| R12c-e,g | big titles, many windows, silent applications | SKIP: needs a peer that owns AT-SPI windows |
| R13, H2 | stopped application (`SIGSTOP`/`SIGCONT` by pid) | yes |
| R14-16 | restart service, registryd, bus | SKIP, manual (they would restart the person's bus) |
| R17 | GTK 4 / Qt / Slint windows | SKIP, manual |
| P1 | completeness never moves while typing in a password field; `completeness_changed` within 50 ms after a boundary, never between | yes |
| H1r7 | Private 60 s: CPU avg < 2 %, no second above 5 % | yes |
| M1 | `window_renamed` on a whole second after private/save/public/key | yes |
| H26 | per ordinary application (by kind only, never named): root children, `GetChildren` failed; `complete` true < 10 s | yes (reports) |
| DEP | `signals_dropped` moves: `complete` false at once, true only after a full listing, then on the grid | yes (SKIP if the bus cannot be flooded) |

P1 note: the peer's flood stops before the 12 keys are typed (a flood that never stops moves the
shown counters on every step of the grid by design), so the typing check runs on the tail of a
drained ration; whole-grid timing is checked separately with a second flood.
