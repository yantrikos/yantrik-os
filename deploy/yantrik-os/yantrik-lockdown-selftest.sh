#!/bin/bash
# yantrik-lockdown's own fallback gives perception-service its file capabilities back after its chown (the kernel drops them when a
# file changes owner), as yantrik-update's grant_perception does. The script is root-only and its prefix is fixed on purpose, so this
# reads it: the grant is there, uses the same two capabilities as the updater, comes after the chown, and can never fail the lock-down.
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=selftest-lib.sh
. "$here/selftest-lib.sh"
lock="$(cat "$here/yantrik-lockdown")"
upd="$(cat "$here/yantrik-update")"
caps='cap_sys_admin,cap_net_admin=ep'
has "the updater's grant" "setcap $caps" "$upd"
has "the fallback's grant" "setcap $caps \"\$PREFIX/bin/perception-service\"" "$lock"
fn="$(printf '%s\n' "$lock" | sed -n '/^lock_down() {/,/^}/p')"
has "lock_down grants after its chown" 'grant_perception' "$fn"
chown_at="$(printf '%s\n' "$fn" | grep -n 'chown -R root:root' | head -1 | cut -d: -f1)"
grant_at="$(printf '%s\n' "$fn" | grep -n 'grant_perception' | head -1 | cut -d: -f1)"
is "the grant comes after the chown" yes "$([ -n "$chown_at" ] && [ -n "$grant_at" ] && [ "$grant_at" -gt "$chown_at" ] && echo yes || echo no)"
grant="$(printf '%s\n' "$lock" | sed -n '/^grant_perception() {/,/^}/p')"
has "a missing setcap is said, not fatal" 'return 0' "$grant"
lacks "the grant never returns 1" 'return 1' "$grant"
bash -n "$here/yantrik-lockdown" && echo "  ok   the script parses" || { echo "  FAIL the script parses"; fails=$((fails + 1)); }
[ "$fails" = 0 ] && echo "yantrik-lockdown selftest: all ok" || { echo "yantrik-lockdown selftest: $fails failed"; exit 1; }
