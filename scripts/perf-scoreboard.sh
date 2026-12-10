#!/usr/bin/env bash
# perf-scoreboard.sh — numbers for how fast the desktop is, kept build to build (#1600).
# Run AS THE PERSON on a test VM, in the desktop session, against the installed build:
#   scripts/perf-scoreboard.sh        prints one JSON object and appends it to the history file
#   scripts/perf-scoreboard.sh check RESULT.json BUDGETS     only the budget check
# Env: PERF_HISTORY (default ~/.local/state/yantrik/perf-history.jsonl), PERF_BUDGETS (default
#      scripts/perf-budgets.conf), IDLE_SECS (60), RUNS (5), PERF_YOS (the yos command).
# Exit: 0 within budget, 1 a measure over budget (named, with number and budget), 2 internal error.
# Needs wlrctl (app windows) and yos (shell screens). All logic is in perf_scoreboard.py.
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PERF_BUDGETS="${PERF_BUDGETS:-$HERE/perf-budgets.conf}"
exec python3 "$HERE/perf_scoreboard.py" "${@:-run}"
