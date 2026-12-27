#!/bin/bash
# Checks for the Mind's start-on-choice wiring in harness-isolation.sh (#1759):
#   bash deploy/yantrik-os/harness-mind-selftest.sh
#
# The Mind is installed with its unit present and not enabled; it starts when the person chooses
# it. systemd is a recorder here and no root is needed. This was part A of
# harness-isolation-selftest.sh until that file passed its 600-line cap.
set -u
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
. "$here/selftest-lib.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
up="$repo/deploy/yantrik-os/yantrik-update"

PREFIX="$work/opt"; BIN_DIR="$PREFIX/bin"
say() { :; }; info() { printf '%s\n' "$*" >> "$work/said"; }; warn() { printf '%s\n' "$*" >> "$work/said"; }
fail() { printf '%s\n' "FAIL: $*" >> "$work/said"; exit 1; }
tree_is_roots() { return 0; }
desktop_owner() { printf 'nobody'; }
migrate_if_needed() { :; }
elevate() { :; }
reconcile_minds() { :; }; reconcile_mind_egress_units() { :; }; reconcile_mind_units() { :; }
reconcile_egress() { :; }; reconcile_mind_egress() { :; }
export YANTRIK_SELFTEST=1 HI_HEADROOM_KB=0 HI_RESERVE_KB=0 HI_HOLD=0 HI_UNIT_DIR="$work/units" HI_DOOR="$work/door" HI_BASE="$work/mind/harness" HI_USER=nobody HI_GROUP=nogroup HI_STATE="$work/state" HI_LOCK="$work/lock" HI_PROC="$work/proc"
# shellcheck source=deploy/yantrik-os/harness-isolation.sh
. "$here/harness-isolation.sh"

echo "== A. Yantrik Mind: installed, started only for a person who chose it (#1759)"
mind_run() { # mind_run <chosen|unchosen> <installed|missing> <settle | start mind | stop mind>: what was asked of systemd
  local c="$1" i="$2"; shift 2
  ( log="$work/mind-systemctl"; : > "$log"
    systemctl() { printf '%s\n' "$*" >> "$log"; }
    hi_mind_present() { [ "$i" = installed ]; }
    hi_mind_chosen() { [ "$c" = chosen ] && printf yes || printf no; }
    id() { if [ "${1:-}" = -u ]; then printf 0; else command id "$@"; fi; }
    if [ "$1" = settle ]; then hi_mind_settle; else hi_mind_apply "$1" "$2"; fi ) >/dev/null 2>&1
  cat "$work/mind-systemctl"
}
is "unchosen: the account is set up and nothing is enabled or started" "disable --now yantrik-mind.service" "$(mind_run unchosen installed settle)"
lacks "... no enable and no start was asked of systemd" "enable" "$(mind_run unchosen installed settle; echo asked)"
is "an updated machine whose saved choice is the Mind keeps it running (enabled and started)" "enable --now yantrik-mind.service" "$(mind_run chosen installed settle)"
is "choosing it starts it" "enable --now yantrik-mind.service" "$(mind_run unchosen installed start mind)"
is "un-choosing it stops it, and it will not start at boot" "disable --now yantrik-mind.service" "$(mind_run chosen installed stop mind)"
is "no Mind on the machine: nothing is asked of systemd" "" "$(mind_run chosen missing settle)"
# #2039: the default Mind is the person's too, but only while they never chose, the desktop kept that it set it up, and
# it was seen to answer (`installed` alone is no proof of that). hi_mind_chosen_by <preferred> <default> <answered> <running>.
is "chosen: the Mind" "yes" "$(hi_mind_chosen_by mind "" "" no)"
is "never chose, the desktop set the Mind up as the default and it answered: the Mind" "yes" "$(hi_mind_chosen_by "" mind true no)"
is "... installed but not seen to answer: not the Mind" "no" "$(hi_mind_chosen_by "" mind false no)"
is "... an older record that says nothing of an answer, and not running: not the Mind" "no" "$(hi_mind_chosen_by "" mind "" no)"
is "never chose, and nothing was recorded: not the Mind" "no" "$(hi_mind_chosen_by "" "" "" no)"
is "never chose, and Hermes was the default: not the Mind" "no" "$(hi_mind_chosen_by "" hermes "" no)"
is "chose Hermes after the Mind was the default: not the Mind" "no" "$(hi_mind_chosen_by hermes mind true yes)"
is "chose the built-in after the Mind was the default: not the Mind" "no" "$(hi_mind_chosen_by companion mind true yes)"
# A record that is missing, empty or cut reads as nothing: never a reason to stop a Mind that runs.
is "an unreadable record and the Mind running: it is left running" "yes" "$(hi_mind_chosen_by "" "" "" yes)"
is "... a record cut after its default, the Mind running: left running" "yes" "$(hi_mind_chosen_by "" mind "" yes)"
is "... but a record that says it did not answer is believed" "no" "$(hi_mind_chosen_by "" mind false yes)"
is "an unreadable record and the Mind not running: nothing is started" "no" "$(hi_mind_chosen_by "" "" "" no)"
# What is read from the person's files: the same words, however the record was cut.
mind_read() { # mind_read <record text>: the default and the answer the updater reads from it
  printf '%s' "$1" > "$work/rec.json"
  printf '%s %s' "$(hi_mind_record_field "$work/rec.json" default)" "$(hi_mind_record_field "$work/rec.json" answered)"
}
is "the record's words are read from a whole record" "mind true" "$(mind_read '{"tries":2,"mind_tries":1,"announced":false,"default":"mind","answered":true}')"
is "... from one that says it did not answer" "mind false" "$(mind_read '{"default":"mind","answered":false}')"
is "... from an empty one" " " "$(mind_read '')"
is "... from one cut in the middle of a word" " " "$(mind_read '{"tries":2,"def')"
is "start refuses a Mind that is not installed and set up" "" "$(mind_run unchosen missing start mind)"
no "start takes only the Mind" bash -c "$(declare -f fail hi_mind_apply); HI_MIND_UNIT=x; fail() { exit 1; }; id() { printf 0; }; hi_mind_apply start hermes"
# #2039 point 1: on a machine that was just installed the system unit is not there yet, only the user unit the image
# carries. Starting the Mind lays down its own units first, as hi_ready does for Hermes, and tells nobody to run a command.
mind_start_steps() { # mind_start_steps <unit present before the reconcile: yes|no>: what ran, in order, and what was said
  ( log="$work/mind-steps"; : > "$log"; : > "$work/said"; there="$1"
    systemctl() { printf 'systemctl %s\n' "$*" >> "$log"; }
    reconcile_minds() { printf 'minds\n' >> "$log"; }; reconcile_mind_egress_units() { printf 'egress-units\n' >> "$log"; }
    reconcile_mind_units() { printf 'units\n' >> "$log"; [ "$there" = no ] && there=yes; }
    reconcile_egress() { printf 'egress\n' >> "$log"; }; reconcile_mind_egress() { printf 'mind-egress\n' >> "$log"; }
    hi_mind_present() { [ "$there" = yes ]; }
    id() { if [ "${1:-}" = -u ]; then printf 0; else command id "$@"; fi; }
    hi_mind_apply start mind ) >/dev/null 2>&1
  tr '\n' ' ' < "$work/mind-steps"
}
is "start on a fresh machine lays down the Mind's units first, then starts it" "minds egress-units units egress mind-egress systemctl enable --now yantrik-mind.service " "$(mind_start_steps no)"
mind_start_steps no >/dev/null
lacks "... and tells nobody to run a command in a terminal" "migrate-minds" "$(cat "$work/said")"
is "start on a machine that has the units reconciles the same and starts it" "minds egress-units units egress mind-egress systemctl enable --now yantrik-mind.service " "$(mind_start_steps yes)"
lacks "a Mind the reconcile cannot lay down is not met with a command to type" "sudo yantrik-update" "$(sed -n '/^hi_mind_apply()/,/^}/p' "$here/harness-isolation.sh")"
has "migrate-minds settles the Mind and never enables it itself" "hi_mind_settle" "$(sed -n '/^cmd_migrate_minds()/,/^}/p' "$up")"
lacks "... no unconditional enable of the Mind's unit in it" "systemctl enable --now yantrik-mind" "$(sed -n '/^cmd_migrate_minds()/,/^}/p' "$up")"
iso="$repo/deploy/yantrik-os/build-debian-iso.sh"
lacks "the image never enables the Mind" "systemctl --global enable yantrik-mind" "$(cat "$iso")"
has "... and checks it is installed and not enabled" "is enabled in the image" "$(cat "$iso")"
has "the Mind's manifest names its unit as a system service" "system: true" "$(cat "$repo/harnesses/mind/harness.yaml")"
has "... and the sudo'd updater takes start and stop for it" "start/stop hermes/mind" "$(cat "$here/yantrik-update-args")"

echo
if [ "$fails" = 0 ]; then echo "all selftest checks passed"; exit 0; fi
echo "$fails selftest check(s) failed"; exit 1
