#!/bin/bash
# Sourced by harness-isolation.sh, not run: what a harness move needs before it starts, and what it
# leaves behind when it does not finish (#411). Split out of that file to keep both under 600 lines.
#
# 520's gate ran the first move on a disk with 4.5 GB free and it stopped at ENOSPC, after which the
# unfinished copy (1.5 GB) kept the disk full, the person's gateway was started into the full disk
# and crash-looped while the updater said it was "running again, as it was", and the next update
# started the whole move over again. Each of those is answered here:
#
#   - room is measured BEFORE anything is copied or installed (hi_room_check), against the person's
#     data plus the install headroom plus a floor the system keeps;
#   - an unfinished copy is DELETED, not kept (hi_discard_unfinished): it is a copy the mind account
#     made, never the person's data (theirs is not touched until the move has been proved), and a
#     kept copy is gigabytes that hold the disk full. Kept instead: one line (reason and time) in
#     root's own state, which is also what stops an automatic retry;
#   - the person's gateway is only said to be running when it has stayed up and its lock names a live
#     process (hi_person_gateway_back); otherwise the sentence says what is true;
#   - a failed move is tried again once per build by an apply or reconcile (hi_auto_blocked, hi_retrying,
#     #1641); a rollback's marker blocks the automatic move (#1076). A success clears both.
#
# Needs from harness-isolation.sh, at call time: HI_*, hi_knob, info warn fail, hi_as_owner,
# hi_as_mind, hi_home, hi_unit, hi_person_dir, hi_code_dirs, hi_person_tops, hi_person_extra,
# hi_migrated, HI_PY_TREE.

# KB. The install of Hermes's code and its tools measured about 1.5 GB on 520; twice that is asked.
HI_HEADROOM_KB="$(hi_knob HI_HEADROOM_KB 3145728)"
# What must still be free when the move is done: the journal, the person's own work, root's reserve.
HI_RESERVE_KB="$(hi_knob HI_RESERVE_KB 524288)"
HI_DF="$(hi_knob HI_DF df)"
# How long the person's gateway must stay up to be called running (after it is first active). 520
# measured a crash loop on a full disk: first exit 7 s after the start, then every ~29 s, so the
# hold is longer than one restart interval plus a margin.
HI_HOLD="$(hi_knob HI_HOLD 40)"

# The tree a harness moves, by one program so that what is listed, copied and compared cannot
# disagree. `list`: NUL-separated relative paths of the files and links to move. `digest`: the
# count and one hash over their names and contents. Links are listed and hashed by their target
# text, never followed. A directory that cannot be entered stops both (exit 3, the path on stderr):
# the room check then refuses before anything is copied (hi_data_kb). Lives here, not in
# harness-isolation.sh, to keep that file under 600 lines.
HI_PY_TREE='
import glob, hashlib, os, stat, sys
mode, root, top, skip, extra = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4].split(":"), sys.argv[5]
skip = [s for s in skip if s]
def unreadable(err):
    # A directory the person cannot enter would be left out of the list, the copy and the count without
    # a word (os.walk skips it): the move would then drop its contents. Say which, and stop.
    sys.stderr.write("cannot read %s: %s\n" % (err.filename, err.strerror))
    sys.exit(3)
def skipped(rel):
    return any(rel == s or rel.startswith(s + "/") for s in skip)
# Reuse the exact list handed to tar. Newly created files remain in the kept home.
found = []
if mode == "manifest":
    found = [os.fsdecode(p) for p in sys.stdin.buffer.read().split(b"\0") if p]
for one in filter(None, top.split(":")):
  if os.path.isdir(os.path.join(root, one)) and not os.path.islink(os.path.join(root, one)):
    for here, dirs, files in os.walk(os.path.join(root, one), followlinks=False, onerror=unreadable):
        rel = os.path.relpath(here, root)
        dirs[:] = sorted(d for d in dirs if not skipped(os.path.join(rel, d)))
        for d in list(dirs):
            if os.path.islink(os.path.join(here, d)):
                found.append(os.path.join(rel, d))
        for f in sorted(files):
            full = os.path.join(here, f)
            if not skipped(os.path.join(rel, f)) and (os.path.islink(full) or os.path.isfile(full)):
                found.append(os.path.join(rel, f))
for pattern in filter(None, extra.split(":")):
    for path in sorted(glob.glob(os.path.join(root, pattern))):
        if os.path.islink(path) or os.path.isfile(path):
            found.append(os.path.relpath(path, root))
found = sorted(set(found))
if mode == "audit":
    # Only sessions created after the snapshot may stay with the personal
    # copy. A new WAL or missing file is a reason to retry, never to commit.
    selected = {os.fsdecode(p) for p in sys.stdin.buffer.read().split(b"\0") if p}
    live = set(found)
    late = live - selected
    if selected - live or any(not p.startswith(".hermes/sessions/") for p in late):
        sys.exit(4)
    def count(path):
        if os.path.islink(path):
            return 0
        return sum(len(files) for _, _, files in os.walk(path))
    print(len(late), "new session files,", count(os.path.join(root, ".hermes/logs")),
          "logs and", count(os.path.join(root, ".hermes/.cache")), "cache files stay in your original copy")
    sys.exit(0)
if mode == "list":
    sys.stdout.buffer.write(b"\0".join(p.encode("utf-8", "surrogateescape") for p in found))
    sys.exit(0)
digest = hashlib.sha256()
for rel in found:
    full = os.path.join(root, rel)
    digest.update(rel.encode("utf-8", "surrogateescape") + b"\0")
    if os.path.islink(full):
        digest.update(b"L" + os.readlink(full).encode("utf-8", "surrogateescape"))
    elif os.path.isfile(full):
        # Never blocks on a file swapped for a FIFO after the walk, and reads only regular files.
        try:
            fd = os.open(full, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
        except OSError:
            digest.update(b"?")
        else:
            with os.fdopen(fd, "rb") as f:
                if stat.S_ISREG(os.fstat(f.fileno()).st_mode):
                    for block in iter(lambda: f.read(1 << 20), b""):
                        digest.update(block)
                else:
                    digest.update(b"?")
    digest.update(b"\0")
print(len(found), digest.hexdigest())
'

# ── Room ───────────────────────────────────────────────────────────────────────────────

# A stopped unit cannot keep appending to the files being hashed. A unit
# that was absent may reject stop, but must still be confirmed inactive.
hi_pause_person_unit() { # <unit> <owner> <previous state>
  local state
  systemctl --user -M "$2@" stop "$1" >/dev/null 2>&1 || [ "$3" = idle ] || return 1
  state="$(systemctl --user -M "$2@" show -p ActiveState --value "$1" 2>/dev/null)" || return 1
  [ "$state" = inactive ] || [ "$state" = failed ]
}

# Copy the person's Hermes data into the mind account's home, as the person (reading) and as the
# mind (writing, umask 077), then compare count and hash on both sides. The person's copy is not
# touched; if the numbers differ, nothing is used.
hi_copy_data() ( # <name> <owner> <home>
  local name="$1" skip extra top dest before after files kept
  set -o pipefail
  umask 077
  files="$(mktemp)" || return 1
  trap 'rm -f -- "$files"' EXIT
  skip="$(hi_code_dirs "$name")"; extra="$(hi_person_extra "$name")"; top="$(hi_person_tops "$name")"; dest="$(hi_home "$name")"
  HI_TIMEOUT=$HI_COPY_TIMEOUT hi_as_owner python3 -I -c "$HI_PY_TREE" list "$3" "$top" "$skip" "$extra" >"$files" || return 1
  [ -s "$files" ] || return 1
  before="$(HI_TIMEOUT=$HI_COPY_TIMEOUT hi_as_owner python3 -I -c "$HI_PY_TREE" manifest "$3" "" "" "" <"$files")" || return 1
  # The producer runs as the person and the consumer as the mind account; tar on the consumer side
  # refuses absolute names and `..`, and everything it makes is the mind account's.
  HI_TIMEOUT=$HI_COPY_TIMEOUT hi_as_owner sh -c 'cd "$1" && tar --null --no-recursion -T - -cf -' sh "$3" <"$files" \
    | HI_TIMEOUT=$HI_COPY_TIMEOUT hi_as_mind sh -c 'umask 077; cd "$1" && tar -xf -' sh "$dest" || return 1
  after="$(HI_TIMEOUT=$HI_COPY_TIMEOUT hi_as_mind python3 -I -c "$HI_PY_TREE" digest "$dest" "$top" "$skip" "$extra")" || return 1
  [ "$before" = "$after" ] || { warn "the copy of $name differs from its source (${before%% *} files, then ${after%% *})"; return 1; }
  kept="$(HI_TIMEOUT=$HI_COPY_TIMEOUT hi_as_owner python3 -I -c "$HI_PY_TREE" audit "$3" "$top" "$skip" "$extra" <"$files")" || return 1
  info "$kept"
  info "${before%% *} files of your $name moved to its own account and counted twice"
)

hi_free_kb() { # free KB on the disk the harnesses' home is on (the nearest directory that exists)
  local p="$HI_BASE"
  while [ ! -d "$p" ] && [ "$p" != / ]; do p="$(dirname "$p")"; done
  "$HI_DF" -Pk "$p" 2>/dev/null | awk 'NR==2 {print $4 + 0}'
}

hi_data_kb() { # <name> <home>: KB of what the copy would write (the code is reinstalled, not copied)
  # Fails (non-zero, nothing printed) when it cannot be measured: a guess of 0 would pass the check.
  hi_as_owner bash -c 'set -o pipefail; cd "$1" && python3 -I -c "$2" list "$1" "$3" "$4" "$5" | xargs -0 -r du -sk -- 2>/dev/null | awk "{s += \$1} END {print s + 0}"' \
    sh "$2" "$HI_PY_TREE" "$(hi_person_tops "$1")" "$(hi_code_dirs "$1")" "$(hi_person_extra "$1")"
}

hi_stale_kb() { # KB of unfinished copies an older build kept: freed before the move, so they count
  local home k=0 d; home="$(hi_home "$1")"
  for d in "$home.failed" "$home.failed.new"; do
    [ -d "$d" ] && k=$((k + $(hi_as_mind du -sk "$d" 2>/dev/null | awk '{print $1 + 0}')))
  done
  printf '%s' "$k"
}

hi_make_writable() { # <paths...>: a tree the account made may hold read-only directories (Go module caches)
  hi_as_mind find "$@" -xdev -type d -exec chmod u+rwx {} + 2>/dev/null || true
}

hi_discard_stale() { # <name>: removes the full copies an older build kept; fails if one is still there
  local home d; home="$(hi_home "$1")"
  hi_make_writable "$home.failed" "$home.failed.new"
  hi_as_mind rm -rf "$home.failed.new" "$home.failed" 2>/dev/null
  for d in "$home.failed" "$home.failed.new"; do
    ! hi_as_mind test -e "$d" && ! hi_as_mind test -L "$d" || return 1
  done
}

# <name> <home> <person-has-one: yes|no>: refuses, in a sentence, when the disk cannot hold the move.
# Nothing has been changed when this runs: it comes before the mind account's directory is made.
hi_room_check() {
  local data=0 free stale need
  if [ "$3" = yes ]; then
    data="$(hi_data_kb "$1" "$2")" && [ -n "$data" ] || {
      hi_note_failure "$1" "could not measure your Hermes's data"
      fail "$1 was not moved: your Hermes's data could not be measured, so there is no telling whether the disk can hold it. Nothing was changed. Run: sudo yantrik-update harness install $1 once $2 can be read"
    }
  fi
  free="$(hi_free_kb)"; free="${free:-0}"
  stale="$(hi_stale_kb "$1")"
  need=$((data + HI_HEADROOM_KB + HI_RESERVE_KB))
  if [ $((free + stale)) -ge "$need" ]; then
    # Stale copies count as room, so they are freed here on every path (not only where the move
    # later discards them); if one cannot be freed it does not count.
    [ "$stale" = 0 ] && return 0
    hi_discard_stale "$1" && return 0
    stale=0
    [ "$free" -lt "$need" ] || return 0
  fi
  hi_note_failure "$1" "not enough room: needs about $((need / 1024)) MB, $(((free + stale) / 1024)) MB free"
  fail "$1 was not moved: it needs about $((need / 1024)) MB free on this disk (your Hermes's data $((data / 1024)) MB, its install $((HI_HEADROOM_KB / 1024)) MB, and $((HI_RESERVE_KB / 1024)) MB left for the system) and $(((free + stale) / 1024)) MB is free. Nothing was changed. Free some room, then run: sudo yantrik-update harness install $1"
}

# ── The note a failed move leaves (root's, small, never a tree) ─────────────────────────

hi_failure_file() { printf '%s/%s.failed' "$HI_STATE" "$1"; }
hi_rolledback_file() { printf '%s/%s.rolledback' "$HI_STATE" "$1"; }
# The build the updater is (its BUILD marker's git=), written into a failure note: a new build may fix the failure.
hi_build_id() { sed -n 's/^git=//p' "${PREFIX:-/opt/yantrik}/BUILD" 2>/dev/null | head -n 1 | tr -cd 'A-Za-z0-9._-'; }
hi_note_failure() { # <name> <reason>: replaced by the next failure, cleared by a success. Line 1: failed <time> <reason>; line 2: build <id>
  local f; f="$(hi_failure_file "$1")"
  [ ! -L "$f" ] || rm -f "$f"
  install -d -m 0755 -o root -g root "$HI_STATE" 2>/dev/null || [ -d "$HI_STATE" ] || return 0
  { printf 'failed %s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$2" | tr -d '\000-\010\013-\037\177'
    printf 'build %s\n' "$(hi_build_id | grep . || echo unknown)"; } > "$f.new" 2>/dev/null \
    && chmod 0644 "$f.new" && mv -f "$f.new" "$f" 2>/dev/null || true
}
hi_clear_failure() { # a success clears the failure note and the rollback marker with it
  rm -f "$(hi_failure_file "$1")" "$(hi_failure_file "$1").new" "$(hi_rolledback_file "$1")" "$(hi_rolledback_file "$1").new"; return 0
}
hi_failure_text() { # <name>: "<time> <reason>" of the last failed move, if there is a note
  local f; f="$(hi_failure_file "$1")"
  [ -f "$f" ] && [ ! -L "$f" ] && sed -n '1s/^failed //p' "$f"
}
hi_failure_build() { # <name>: the build the last failed move ran on (empty if the note has none)
  local f; f="$(hi_failure_file "$1")"
  [ -f "$f" ] && [ ! -L "$f" ] && sed -n '2s/^build //p' "$f"
}

# Back off for 15 minutes on the same build, then allow a later reconcile to
# retry. A new build or an explicit request can try immediately. A rollback
# is not a failed move and is recorded apart (hi_note_rollback): its marker blocks the automatic move
# whatever failure note is there, until a move succeeds (hi_mark_migrated clears it) or the person asks.
hi_rollback_phrase="was rolled back, so no move was tried"
hi_write_rolledback() { # <name>: the marker, written whole (repairs a legacy note's missing marker too)
  local f; f="$(hi_rolledback_file "$1")"
  [ ! -L "$f" ] || rm -f "$f"
  install -d -m 0755 -o root -g root "$HI_STATE" 2>/dev/null || [ -d "$HI_STATE" ] || return 0
  printf 'rolledback %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" > "$f.new" 2>/dev/null \
    && chmod 0644 "$f.new" && mv -f "$f.new" "$f" 2>/dev/null || true
}
# Is the note there a rollback's? Either the marker, or the one-line note a build before this one wrote
# for a rollback (<name>.failed with the phrase, no marker, no build line): that one is read as a rollback
# and the marker is written, so the state is repaired once.
hi_rolled_back() { # <name>
  local m t; m="$(hi_rolledback_file "$1")"
  [ -f "$m" ] && [ ! -L "$m" ] && return 0
  t="$(hi_failure_text "$1")" || return 1
  case "$t" in *"$hi_rollback_phrase"*) hi_write_rolledback "$1"; return 0 ;; esac
  return 1
}
hi_auto_blocked() { # <name>: succeeds (and says why) when an automatic move must not start
  local t b cur when now
  if hi_rolled_back "$1"; then
    info "$1 stays the person's: the update that moves it to the mind account was rolled back, so no move is tried unasked. When you want it, run: sudo yantrik-update harness install $1"
    return 0
  fi
  t="$(hi_failure_text "$1")" || return 1
  [ -n "$t" ] || return 1
  b="$(hi_failure_build "$1")"; cur="$(hi_build_id)"
  [ "${b:-unknown}" = "${cur:-unknown}" ] || return 1
  when="$(date -u -d "${t%% *}" +%s 2>/dev/null)" || return 1
  now="$(date -u +%s)" || return 1
  [ "$now" -ge "$when" ] && [ "$((now - when))" -lt 900 ] || return 1
  info "$1 stays the person's: the move failed on this build for: ${t#* }. An update can retry after 15 minutes, or press Move in Settings now."
}
# A move that is being tried again (by an update on a new build, or because the person asked): says
# so. For a rollback's note the sentence is the rollback's, not "the last move failed".
hi_retrying() { # <name>
  local t; t="$(hi_failure_text "$1")" || t=""
  if hi_rolled_back "$1"; then
    info "$1: the update that moves it to the mind account was rolled back, so no move was tried; trying it now. It says below how it ends"
    return 0
  fi
  [ -n "$t" ] || return 1
  info "$1: the last move to the mind account failed ($t); trying it again now. It says below how it ends"
}

# A rollback leaves a marker (<name>.rolledback, beside any failure note, which keeps its own reason) for
# a harness that is still the person's, so the next apply (which brings this build's installer back
# beside this updater) does not start the move unasked (the 520 gate on #1076). `harness install` or
# `migrate-harnesses` by hand is the way back, and a success clears the marker.
hi_note_rollback() {
  local name
  for name in hermes; do
    hi_migrated "$name" && continue
    hi_write_rolledback "$name"
    # With no failure noted, also the one line a build before this one writes, so a person who rolls back
    # to such a build (which knows only <name>.failed) is blocked there too.
    [ -n "$(hi_failure_text "$name")" ] || hi_write_old_note "$name"
  done
}
hi_write_old_note() { # <name>: "failed <time> <phrase>", one line, as the build before #1641 wrote it
  local f; f="$(hi_failure_file "$1")"
  [ ! -L "$f" ] || rm -f "$f"
  printf 'failed %s the update that moves it to the mind account %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$hi_rollback_phrase" > "$f.new" 2>/dev/null \
    && chmod 0644 "$f.new" && mv -f "$f.new" "$f" 2>/dev/null || true
}

# ── Leaving things as they were ─────────────────────────────────────────────────────────

# What the mind account made while trying: removed, together with the full copies an older build kept
# as <home>.failed. A copy, not the person's data, and gigabytes; nothing of it is kept.
hi_discard_unfinished() { # <name> <why>
  local home; home="$(hi_home "$1")"
  hi_discard_stale "$1" || { warn "could not remove an old unfinished copy next to $home ($2): the disk may stay full"; return 1; }
  [ -n "$(hi_as_mind ls -A "$home" 2>/dev/null)" ] || return 0
  hi_make_writable "$home"
  hi_as_mind rm -rf "$home" 2>/dev/null
  if [ -n "$(hi_as_mind ls -A "$home" 2>/dev/null)" ]; then
    warn "could not remove the unfinished copy in $home ($2): it is still there and the disk may stay full. Your own files were not touched"
    return 1
  fi
  hi_as_mind sh -c 'umask 077; mkdir -p "$1"' sh "$home"
  info "removed the unfinished copy of $1 in $home ($2): it was a copy the mind account made, not your data, and a kept one would keep the disk full. Your own files were not touched"
}

# Is the person's own gateway really back? Active; still active at the end of a hold longer than a
# restart interval, checked every second, with no restart counted (a crash loop is active for a
# moment each time); and a lock (gateway.pid) naming a live process of THIS unit (its MainPID, or
# one in its cgroup). No lock after the hold counts as not verified. Prints the reason when not.
hi_gateway_steady() { # <unit> <owner>: fails, saying why, if the unit is down or has restarted
  local nr
  systemctl --user -M "$2@" is-active --quiet "$1" 2>/dev/null || { printf 'it started and then stopped'; return 1; }
  nr="$(systemctl --user -M "$2@" show -p NRestarts --value "$1" 2>/dev/null)"
  [ "${nr:-0}" = 0 ] || { printf 'it keeps restarting (%s times)' "$nr"; return 1; }
}
hi_person_gateway_back() { # <name> <owner> <home>
  local unit n=0 t=0 pid mp; unit="$(hi_unit "$1")"
  systemctl --user -M "$2@" start "$unit" >/dev/null 2>&1 || { printf 'it would not start'; return 1; }
  while [ "$n" -lt 30 ]; do
    systemctl --user -M "$2@" is-active --quiet "$unit" 2>/dev/null && break
    sleep 1; n=$((n + 1))
  done
  [ "$n" -lt 30 ] || { printf 'it was not active after 30 s'; return 1; }
  while [ "$t" -lt "$HI_HOLD" ]; do
    sleep 1; t=$((t + 1))
    hi_gateway_steady "$unit" "$2" || return 1
  done
  hi_gateway_steady "$unit" "$2" || return 1
  pid="$(hi_as_owner sh -c 'f="$1/$2/gateway.pid"; [ -f "$f" ] && grep -o "[0-9][0-9]*" "$f" | head -n 1' sh "$3" "$(hi_person_dir "$1")" 2>/dev/null)"
  [ -n "$pid" ] || { printf 'its lock (gateway.pid) was not there after %s s, so it could not be checked' "$HI_HOLD"; return 1; }
  hi_as_owner kill -0 "$pid" 2>/dev/null || { printf 'its lock names process %s, which is not running' "$pid"; return 1; }
  mp="$(systemctl --user -M "$2@" show -p MainPID --value "$unit" 2>/dev/null)"
  [ "$pid" = "$mp" ] || grep -q "/$unit\$" "$HI_PROC/$pid/cgroup" 2>/dev/null \
    || { printf 'its lock names process %s, which is not this unit'"'"'s' "$pid"; return 1; }
}

# The proofs. They end with 4 when all that is missing is the desktop's word, because it is locked: after an
# update it is, until somebody signs in, and that is when a move runs by itself, so each was undone (#2161).
# Nothing else would then notice a gateway that dies and is started again and again, so systemd is asked.
hi_prove() { # <name>
  local proved=0 unit restarts; unit="$(hi_unit "$1")"
  restarts="$(systemctl show -p NRestarts --value "$unit" 2>/dev/null)"
  hi_run_installer "$1" prove 200 || proved=$?
  [ "$proved" = 4 ] || return "$proved"
  if ! systemctl is-active --quiet "$unit" 2>/dev/null || [ -z "$restarts" ] || [ "$(systemctl show -p NRestarts --value "$unit" 2>/dev/null)" != "$restarts" ]; then
    warn "$unit did not stay up while it was checked (journalctl -u $unit)"
    return 1
  fi
  info "$1 runs and remembers. The desktop is locked, so its model and whether it reaches the desktop were not checked: Settings, under Minds, shows that once you have signed in"
}

# A failed install puts the person's own Hermes back as it was: the system unit off (unless it had
# already moved: then its working gateway is left alone), the unfinished copy removed (before the
# gateway is started, which needs the room), the failure noted, the person's gateway started again if
# it was running, and the sentence about it true.
hi_abort() { # <name> <was-active: active|idle|none> <owner> <reason>
  local unit why free owner_home; unit="$(hi_unit "$1")"
  trap - TERM INT HUP
  warn "$1 was not moved: $4"
  if ! hi_migrated "$1"; then
    systemctl disable --now "$unit" >/dev/null 2>&1 || true
    hi_discard_unfinished "$1" failed
    hi_note_failure "$1" "$4"
  fi
  # Only a move that did not commit gives the person's gateway back: after the marker the system
  # one is the gateway, and two would share the platform's tokens.
  if [ "$2" = active ] && ! hi_migrated "$1"; then
    owner_home="$(getent passwd "$3" | cut -d: -f6)"
    if why="$(hi_person_gateway_back "$1" "$3" "${owner_home:-/}")"; then
      info "your own $1 gateway is running again, as it was"
    else
      free="$(hi_free_kb)"
      warn "your own $1 gateway is NOT running: $why ($(( ${free:-0} / 1024 )) MB free). Your files are as they were. Make room if the disk is full, then run: systemctl --user restart $unit"
    fi
  fi
  fail "$1 is not isolated yet: $4"
}
