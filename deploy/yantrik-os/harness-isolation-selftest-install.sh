# shellcheck shell=bash
# The whole install of a harness under the mind account, with a stand-in installer: one that works, fails, is stopped
# half way, or meets a locked desktop. A part of harness-isolation-selftest.sh, sourced by it: the accounts, the fake
# systemd and is/has/yes/no are its own.
# shellcheck disable=SC2154,SC2034
echo "-- the whole install, with a stand-in installer"
rm -rf "$M" "$M".failed "$M".failed.new
hi_ready hermes
installer_calls="$work/log/installer"; : > "$installer_calls"
hi_run_installer() { # <name> <phase> <secs>: a stand-in that makes what the real one makes
  printf '%s\n' "$2" >> "$installer_calls"
  printf 'installer %s\n' "$2" >> "$work/log/systemctl"
  [ "${STAND_IN_KILL:-}" = "$2" ] && { kill -TERM $BASHPID; sleep 1; }
  [ "${STAND_IN_FAILS:-}" = "$2" ] && return "${STAND_IN_CODE:-1}"
  if [ "$2" = setup ]; then
    sudo_m sh -c 'umask 077; mkdir -p "$1/.hermes/hermes-agent" "$1/.local/bin"; printf "#!/bin/sh\n" > "$1/.local/bin/hermes"; chmod 755 "$1/.local/bin/hermes"' sh "$M"
  fi
  return 0
}
export STAND_IN_FAILS=setup
: > "$work/log/user-active"
( hi_install hermes ) >/dev/null 2>&1; rc=$?
is "a failing installer fails the install" "1" "$rc"
is "... the person's Hermes was not moved or renamed" "yes" "$([ -f "$P/.hermes/config.yaml" ] && [ ! -e "$P/.hermes.yantrik-moved" ] && echo yes || echo no)"
is "... it is not marked as moved" "no" "$(hi_migrated hermes && echo yes || echo no)"
no "... and the unit was never enabled for boot" grep -q '^enable ' "$work/log/systemctl"
yes "... the system unit was turned off" grep -q 'disable --now hermes-gateway.service' "$work/log/systemctl"
yes "... the person's own gateway is running again" grep -q -e '--user -M yk411p@ start hermes-gateway.service' "$work/log/systemctl"
no "... what was half made is removed, not kept (a kept copy keeps the disk full)" test -e "$M.failed"
has "... and the reason is named" "its installer stopped" "$(cat "$work/said")"
is "... and the person's copy is the same" "$before" "$(python3 -I -c "$HI_PY_TREE" digest "$P" .hermes "$(hi_code_dirs hermes)" "$(hi_person_extra hermes)")"

STAND_IN_FAILS=prove
: > "$work/log/systemctl"
( hi_install hermes ) >/dev/null 2>&1; rc=$?
is "a Hermes that starts but fails its proofs is not committed" "1" "$rc"
no "... and was never enabled for boot (enable waits for the proofs)" grep -q '^enable ' "$work/log/systemctl"
is "... and the person's is still in place" "yes" "$([ -f "$P/.hermes/config.yaml" ] && echo yes || echo no)"
# Only the proofs may end with 4 ("the desktop is locked"): from the setup it is a failure like any other.
: > "$work/log/systemctl"
( STAND_IN_FAILS=setup STAND_IN_CODE=4 hi_install hermes ) >/dev/null 2>&1; rc=$?
is "a setup that ends with 4 is a failure" "1" "$rc"
no "... and was never enabled for boot" grep -q '^enable ' "$work/log/systemctl"
# A locked desktop says nothing about a gateway that dies every few seconds; systemd's count does.
: > "$work/log/systemctl"
( STAND_IN_CODE=4 FAKE_CRASHES=1 hi_install hermes ) >/dev/null 2>&1; rc=$?
is "a gateway that keeps crashing is not kept because the desktop is locked" "1" "$rc"
has "... and it is said" "did not stay up while it was checked" "$(cat "$work/said")"
no "... and was never enabled for boot" grep -q '^enable ' "$work/log/systemctl"
echo "-- stopped half way, a PID namespace that is not there, a systemd that cannot (L1, fail closed)"
: > "$work/log/systemctl"; : > "$installer_calls"
STAND_IN_FAILS=; STAND_IN_KILL=setup
( hi_install hermes ) >/dev/null 2>&1; rc=$?
STAND_IN_KILL=
is "a move that is stopped ends like a failure" "1" "$rc"
yes "... the person's own gateway is running again" grep -q -e '--user -M yk411p@ start hermes-gateway.service' "$work/log/systemctl"
yes "... the system unit is off" grep -q 'disable --now hermes-gateway.service' "$work/log/systemctl"
no "... and was never enabled for boot" grep -q '^enable ' "$work/log/systemctl"
has "... and says it was interrupted" "was interrupted" "$(cat "$work/said")"
: > "$work/log/systemctl"
FAKE_PRIVPIDS=no
( hi_install hermes ) >/dev/null 2>&1; rc=$?
FAKE_PRIVPIDS=yes
is "a unit that runs without its own PID namespace is not accepted" "1" "$rc"
has "... and says so" "PrivatePIDs is 'no'" "$(cat "$work/said")"
no "... the proofs never ran on it" grep -q '^installer prove$' "$work/log/systemctl"
: > "$work/log/systemctl"
FAKE_MAINPID=1
( hi_install hermes ) >/dev/null 2>&1; rc=$?
FAKE_MAINPID=4242
is "a main process in PID 1's namespace is not accepted, whatever systemd reports (L3)" "1" "$rc"
has "... and says so" "shares PID 1's PID namespace" "$(cat "$work/said")"
no "... the proofs never ran on it" grep -q '^installer prove$' "$work/log/systemctl"
: > "$work/log/systemctl"; : > "$installer_calls"
FAKE_SYSTEMD=256
( hi_install hermes ) >/dev/null 2>&1; rc=$?
is "a systemd older than 257 refuses before anything changes" "1" "$rc"
has "... and says why" "older than 257" "$(cat "$work/said")"
is "... no installer ran" "0" "$(wc -l < "$installer_calls" | tr -d ' ')"
no "... and the person's gateway was not even stopped" grep -q -e '--user -M yk411p@ stop' "$work/log/systemctl"
: > "$FAKE_RUN_LOG"
no "... nor does a task start" hi_task 5 0 hermes /bin/true
is "... not even to try (systemd-run never called)" "0" "$(wc -c < "$FAKE_RUN_LOG" | tr -d ' ')"
FAKE_SYSTEMD=257
printf 'forged' > "$M/.yantrik-isolated"; chown yk411m "$M/.yantrik-isolated"
no "a marker the harness can write does not make it moved (L5)" hi_migrated hermes

# After an update the desktop is locked until somebody signs in, and that is when the move runs by itself: the
# proofs then end with 4, and nothing is undone.
STAND_IN_FAILS=prove
: > "$work/log/systemctl"
( STAND_IN_CODE=4 hi_install hermes ) >/dev/null 2>&1; rc=$?
is "the install that works succeeds, on a locked desktop too" "0" "$rc"
has "... and the person is told what could not be seen" "The desktop is locked" "$(cat "$work/said")"
is "the phases ran in order, the unit between them" "setup prove" "$(grep -E '^(setup|prove)$' "$installer_calls" | tail -2 | tr '\n' ' ' | sed 's/ $//')"
yes "the person's gateway was stopped before the copy" grep -q -e '--user -M yk411p@ stop hermes-gateway.service' "$work/log/systemctl"
is "... and stopped again when it is disabled, not only disabled (L1)" "2" "$(grep -c -e '--user -M yk411p@ stop hermes-gateway.service' "$work/log/systemctl")"
yes "the system unit was enabled and restarted" grep -q 'enable hermes-gateway.service' "$work/log/systemctl"
yes "it is marked as moved, in root's own state file" test "$(stat -c %U "$HI_STATE/hermes.isolated")" = root
no "... which the account cannot write" sudo_m sh -c "echo x > '$HI_STATE/hermes.isolated'"
is "the unit was enabled only after the proofs passed" "yes" "$(awk '/^installer prove$/{p=NR} /^enable hermes-gateway.service$/{e=NR} END{print (p && e && p < e) ? "yes" : "no"}' "$work/log/systemctl")"
has "the person is told their keys are still readable in the old copy" "API keys are still in it" "$(cat "$work/said")"
is "the person's old copy is kept, whole, under its new name" "$hashes" "$(sudo_p sh -c 'cd "$1/.hermes.yantrik-moved" && sha256sum config.yaml .env state.db sessions/a.json' sh "$P")"
no "the old ~/.hermes is gone from the person's home" test -e "$P/.hermes"
yes "the Hermes memory file was kept beside it" sh -c "ls '$P'/.hermes.yantrik-moved/outside-home/hermes.db >/dev/null"
yes "the old launcher is kept and the person's hermes is the shim" grep -q yantrik-harness-shim "$P/.local/bin/hermes"
yes "... the old launcher is in the kept directory" grep -q 'old launcher' "$P/.hermes.yantrik-moved/outside-home/launcher"
is "the old user unit is masked" "/dev/null" "$(readlink "$P/.config/systemd/user/hermes-gateway.service")"
yes "... and the file itself is kept" test -f "$P/.hermes.yantrik-moved/hermes-gateway.service"
yes "Settings reads it as installed" test -f "$P/.local/state/yantrik/harnesses/hermes/installed"
no "the person's account cannot read what moved" sudo_p cat "$M/.hermes/.env"
STAND_IN_FAILS=
: > "$work/said"
( hi_install hermes ) >/dev/null 2>&1; rc=$?
is "with every proof passed it succeeds as well" "0" "$rc"
lacks "... and nothing is said about a lock" "The desktop is locked" "$(cat "$work/said")"
