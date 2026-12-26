#!/bin/bash
# Who may give perception-service its two file capabilities (cap_sys_admin: as good as root). The script under test is root-only and its
# prefix is fixed on purpose, so this reads it, with the updater and the text installer beside it:
#
#   - yantrik-lockdown and migrate-ownership adopt a tree that was the person's until now, so a program of theirs may have replaced the
#     file: they give nothing (Codex's review of #1996; a grant there stood in no release);
#   - an update gives them to the bytes it has just put there, in a folder that is root's;
#   - an installer gives them to the image's own copy, after the lock-down's chown has taken them away.
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=selftest-lib.sh
. "$here/selftest-lib.sh"
lock="$(cat "$here/yantrik-lockdown")"
upd="$(cat "$here/yantrik-update")"
inst="$(cat "$here/yantrik-install.sh")"
caps='cap_sys_admin,cap_net_admin=ep'
code() { printf '%s\n' "$1" | grep -v '^[[:space:]]*#'; }
lacks "the lock-down gives no file a capability" 'setcap' "$(code "$lock")"
fn="$(printf '%s\n' "$upd" | sed -n '/^cmd_migrate_ownership() {/,/^}/p')"
has "migrate-ownership is read here" 'chown -R root:root' "$fn"
lacks "migrate-ownership gives no file a capability" 'grant_perception' "$(code "$fn")"
lacks "... by no other name" 'setcap' "$(code "$fn")"
grant="$(printf '%s\n' "$upd" | sed -n '/^grant_perception() {/,/^}/p')"
has "an update gives the two" "setcap $caps" "$grant"
has "... only in a folder that is root's" 'tree_is_roots ||' "$grant"
lock_at="$(printf '%s\n' "$inst" | grep -n 'yantrik-lockdown secure --fresh' | head -1 | cut -d: -f1)"
grant_at="$(printf '%s\n' "$inst" | grep -n "^chroot \"\$M\" setcap $caps" | head -1 | cut -d: -f1)"
is "the text installer gives them, after the lock-down" yes "$([ -n "$lock_at" ] && [ -n "$grant_at" ] && [ "$grant_at" -gt "$lock_at" ] && echo yes || echo no)"
init_at="$(printf '%s\n' "$inst" | grep -n 'update-initramfs -u; then' | head -1 | cut -d: -f1)"
mark_at="$(printf '%s\n' "$inst" | grep -n '/boot/yantrik-on-this-disk"' | tail -1 | cut -d: -f1)"
is "the text installer marks the disk once, when the system can start" yes "$([ "$(printf '%s\n' "$inst" | grep -c '/boot/yantrik-on-this-disk"')" = 1 ] && [ "$mark_at" -gt "$init_at" ] && echo yes || echo no)"
bash -n "$here/yantrik-lockdown" && echo "  ok   the script parses" || { echo "  FAIL the script parses"; fails=$((fails + 1)); }
[ "$fails" = 0 ] && echo "yantrik-lockdown selftest: all ok" || { echo "yantrik-lockdown selftest: $fails failed"; exit 1; }
