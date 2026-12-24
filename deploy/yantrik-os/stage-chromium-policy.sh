#!/bin/sh
# ═══════════════════════════════════════════════════════════════════════════════════════
# stage-chromium-policy.sh — Chromium's no-phone-home policy, put into a root (#1175)
# ═══════════════════════════════════════════════════════════════════════════════════════
#
#   sh stage-chromium-policy.sh ROOT POLICY.json [MARKER] [--flags FLAGS.conf]
#                                     install into ROOT/etc/chromium/policies/managed
#       (sh stage-chromium-policy.sh ROOT --flags FLAGS.conf installs the flags file alone.)
#       --flags: also install the browser's flags file (chromium-flags.conf) as ROOT/etc/chromium.d/yantrik,
#       which Debian's chromium wrapper sources as shell (so it must be exactly the one line we ship).
#       MARKER (a path under ROOT, e.g. opt/yantrik/update-state/chromium-policy): only the image
#       builds pass it. It records the shipped file's sha256, so a deletion before the first
#       `yantrik-update` is the person's and is respected.
#   sh stage-chromium-policy.sh selftest
#
# The one install step. The ISO build, the cloud-image build and `yantrik-update reconcile` all
# call this, so the file's place, name and mode are decided once: root-owned 0644 at
# /etc/chromium/policies/managed/yantrik-no-phone-home.json (Debian's chromium reads that folder).
# The flags file goes the same way, from the same callers: root-owned 0644, its folders real and ours.
# ROOT is / on an installed machine and the rootfs in a build. Only that one file is written: a
# person's own managed policies beside it are never read, changed or removed.
set -eu

NAME=yantrik-no-phone-home.json
DIR=etc/chromium/policies/managed
FLAGS_DIR=etc/chromium.d
FLAGS_NAME=yantrik
# The one line the flags file may hold besides comments and blank lines: the wrapper sources the file
# as shell, as the person, for every Chromium the machine starts.
FLAGS_LINE='export CHROMIUM_FLAGS="$CHROMIUM_FLAGS --force-dark-mode --hide-crash-restore-bubble"'

# A folder this script may write into: a real folder (not a link), owned by whoever runs it (root,
# on every machine and in every build; the caller's own account only in a non-root test run), and
# not writable by group or others. Anything else is somebody's own arrangement and is left alone.
folder_ok() {
    [ ! -L "$1" ] && [ -d "$1" ] || return 1
    [ "$(stat -c %u "$1")" = "$(id -u)" ] || return 1
    [ -z "$(find "$1" -maxdepth 0 -perm /022)" ]
}

refuse() { echo "stage-chromium-policy: refusing: $*" >&2; return 3; }

install_policy() {
    root="$1" src="$2"
    [ -f "$src" ] || { echo "stage-chromium-policy: no $src" >&2; return 1; }
    python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); assert isinstance(d,dict) and d' "$src" \
        || { echo "stage-chromium-policy: $src is not a JSON object" >&2; return 1; }
    root="${root%/}"
    # Each existing component of the path must be a plain folder of ours; only missing ones are made,
    # 0755. An existing folder is never re-owned, re-moded or followed through a link.
    p="$root"
    for c in etc chromium policies managed; do
        p="$p/$c"
        if [ -e "$p" ] || [ -L "$p" ]; then
            folder_ok "$p" || refuse "$p is a link, not a folder, not owned by $(id -un), or writable by others" || return $?
        else
            mkdir -m 0755 "$p"
        fi
    done
    dest="$root/$DIR/$NAME"
    if [ -e "$dest" ] || [ -L "$dest" ]; then
        { [ -f "$dest" ] && [ ! -L "$dest" ]; } || refuse "$dest exists and is not a regular file" || return $?
    fi
    install_atomic "$src" "$dest" "$(dirname "$dest")"
}

# Replace $2 with $1 in one step: written to a hidden temp in the same folder ($3), then renamed over
# the destination, so a reader sees the old file or the new one, never a missing or half-written one.
# The leading dot keeps the temp out of the wrapper's /etc/chromium.d/* glob.
install_atomic() {
    tmp="$(mktemp "$3/.yantrik.XXXXXX")" || return 1
    if [ "$(id -u)" = 0 ]; then
        install -m 0644 -o root -g root "$1" "$tmp"
    else
        install -m 0644 "$1" "$tmp"
    fi || { rm -f "$tmp"; return 1; }
    mv -fT "$tmp" "$2" || { rm -f "$tmp"; return 1; }
}

# Is $1 a flags file we may install: regular, and every line a comment, blank, or exactly FLAGS_LINE
# (at least once). Anything else would run as shell inside every Chromium start.
flags_ok() {
    [ -f "$1" ] && [ ! -L "$1" ] || return 1
    [ "$(grep -v -e '^[[:space:]]*#' -e '^[[:space:]]*$' "$1" | grep -vxF "$FLAGS_LINE" | wc -l)" = 0 ] \
        && grep -qxF "$FLAGS_LINE" "$1"
}

install_flags() {
    root="${1%/}" src="$2"
    flags_ok "$src" || { echo "stage-chromium-policy: $src is not exactly the flags we ship" >&2; return 1; }
    p="$root"
    for c in etc chromium.d; do
        p="$p/$c"
        if [ -e "$p" ] || [ -L "$p" ]; then
            folder_ok "$p" || refuse "$p is a link, not a folder, not owned by $(id -un), or writable by others" || return $?
        else
            mkdir -m 0755 "$p"
        fi
    done
    dest="$root/$FLAGS_DIR/$FLAGS_NAME"
    if [ -e "$dest" ] || [ -L "$dest" ]; then
        { [ -f "$dest" ] && [ ! -L "$dest" ]; } || refuse "$dest exists and is not a regular file" || return $?
    fi
    install_atomic "$src" "$dest" "$(dirname "$dest")"
}

# The marker, the same format `yantrik-update`'s chromium_policy_record writes: one sha256 per line.
# Its folder is made 0755 if missing (the parent must exist) and must be ours alone; the file is root's, 0644.
record_marker() {
    root="${1%/}" src="$2" mk="${3#/}"
    md="$(dirname "$root/$mk")"
    [ -d "$(dirname "$md")" ] || { echo "stage-chromium-policy: no $(dirname "$md")" >&2; return 1; }
    if [ -e "$md" ] || [ -L "$md" ]; then
        folder_ok "$md" || refuse "$md is a link, not a folder, not owned by $(id -un), or writable by others" || return $?
    else
        mkdir -m 0755 "$md"
    fi
    if [ -e "$root/$mk" ] || [ -L "$root/$mk" ]; then
        { [ -f "$root/$mk" ] && [ ! -L "$root/$mk" ]; } || refuse "$root/$mk exists and is not a regular file" || return $?
    fi
    h="$(sha256sum "$src" | cut -d' ' -f1)"
    tmp="$(mktemp "$md/.chromium-policy.XXXXXX")"
    { [ ! -f "$root/$mk" ] || cat "$root/$mk"; printf '%s\n' "$h"; } > "$tmp"
    chmod 0644 "$tmp"
    [ "$(id -u)" != 0 ] || chown root:root "$tmp"
    mv -f "$tmp" "$root/$mk"
}

selftest() {
    t="$(mktemp -d)"; trap 'rm -rf "$t"' EXIT
    here="$(cd "$(dirname "$0")" && pwd)"
    fail() { echo "stage-chromium-policy selftest: $*" >&2; exit 1; }
    mkdir -p "$t/root/$DIR"
    printf '{"HomepageLocation":"https://example.org"}\n' > "$t/root/$DIR/mine.json"
    cp "$t/root/$DIR/mine.json" "$t/mine.before"
    install_policy "$t/root" "$here/chromium-managed-policy.json"
    [ -f "$t/root/$DIR/$NAME" ] || fail "the policy was not installed"
    [ "$(stat -c %a "$t/root/$DIR/$NAME")" = 644 ] || fail "mode is not 0644"
    [ "$(id -u)" != 0 ] || [ "$(stat -c %U "$t/root/$DIR/$NAME")" = root ] || fail "not root-owned"
    cmp -s "$t/mine.before" "$t/root/$DIR/mine.json" || fail "a person's own policy was changed"
    install_policy "$t/root" "$here/chromium-managed-policy.json"    # again: same result
    [ "$(ls "$t/root/$DIR" | wc -l)" = 2 ] || fail "a second run left something else behind"
    printf 'not json' > "$t/bad.json"
    if install_policy "$t/root2" "$t/bad.json" 2>/dev/null; then fail "invalid JSON was installed"; fi
    [ ! -e "$t/root2/$DIR/$NAME" ] || fail "invalid JSON left a file"
    # The shipped policy: valid, and no key outside the ones checked against Chromium's policy list.
    python3 -I - "$here/chromium-managed-policy.json" <<'PY' || fail "the shipped policy has an unknown key, a missing key or a wrong value (see above)"
import json, sys
known = {"GenAILocalFoundationalModelSettings", "BackgroundModeEnabled", "MetricsReportingEnabled",
         "UrlKeyedAnonymizedDataCollectionEnabled", "SyncDisabled",
         # The browser looks like ours on first open (#1504).
         "BookmarkBarEnabled", "ManagedBookmarks", "BrowserThemeColor",
         "RestoreOnStartup", "DefaultBrowserSettingEnabled", "NewTabPageLocation",
         "CookiesAllowedForUrls"}
want = {"BookmarkBarEnabled": False, "ManagedBookmarks": [], "RestoreOnStartup": 5,
        "NewTabPageLocation": "chrome://new-tab-page-third-party/",
        # Debian's Chromium blocks other sites' cookies, which Chrome does not. That stays; the one
        # exception is the frame of Cloudflare's "verify you are human" check (#1926). Nothing wider.
        "CookiesAllowedForUrls": ["https://challenges.cloudflare.com"]}
# NewTabPageLocation is Chromium's plain local new-tab page (chrome://new-tab-page-third-party/; not
# chrome://newtab, which Chromium rewrites to the search engine's remote page, and not
# chrome://new-tab-page/, Google's page with its logo, search box and links, seen on a test VM on 4 Dec
# while the engine was DuckDuckGo). It is set because a profile started before
# this policy holds DuckDuckGo's chrome_newtab URL from master_preferences, in a tracked pref we must
# not edit; the policy overrides it without touching the person's search engine. Left unset on
# purpose: HomepageIsNewTabPage; not a policy at all (BrowserColorScheme); deprecated (PromotionalTabsEnabled).
absent = ("HomepageIsNewTabPage", "BrowserColorScheme", "PromotionalTabsEnabled")
d = json.load(open(sys.argv[1]))
problems = []
if set(d) - known: problems.append("unknown key(s): %s" % sorted(set(d) - known))
problems += ["missing: %s" % k for k in want if k not in d]
problems += ["wrong value: %s = %r" % (k, d[k]) for k, v in want.items() if k in d and d[k] != v]
problems += ["must not be set: %s" % k for k in absent if k in d]
if not isinstance(d.get("BrowserThemeColor"), str) or not d.get("BrowserThemeColor"):
    problems.append("wrong value: BrowserThemeColor")
if problems:
    print("; ".join(problems), file=sys.stderr); sys.exit(1)
PY
    # The flags file is sourced as shell by every Chromium start: its non-comment content is exactly
    # the one line, and nothing else (D).
    [ "$(grep -v -e '^[[:space:]]*#' -e '^[[:space:]]*$' "$here/chromium-flags.conf")" = "$FLAGS_LINE" ] \
        || fail "chromium-flags.conf holds something other than the one dark-UI line"
    grep -q -e '--hide-crash-restore-bubble' "$here/chromium-flags.conf" || fail "the shipped flags do not hide the crash-restore bubble"
    flags_ok "$here/chromium-flags.conf" || fail "the shipped flags file is not accepted by the installer"
    for bad in 'echo hi' 'export CHROMIUM_FLAGS="$CHROMIUM_FLAGS --force-dark-mode --hide-crash-restore-bubble" # x' '. /tmp/x'; do
        { cat "$here/chromium-flags.conf"; printf '%s\n' "$bad"; } > "$t/bad.conf"
        if flags_ok "$t/bad.conf"; then fail "a flags file with an extra line ($bad) was accepted"; fi
    done
    : > "$t/empty.conf"; if flags_ok "$t/empty.conf"; then fail "an empty flags file was accepted"; fi
    # Staged into a scratch root: owner, mode, exact content, folders; the same checks as the policy.
    mkdir -p "$t/f1"; install_flags "$t/f1" "$here/chromium-flags.conf"
    [ "$(stat -c %a "$t/f1/$FLAGS_DIR/$FLAGS_NAME")" = 644 ] || fail "flags file mode is not 0644"
    [ "$(id -u)" != 0 ] || [ "$(stat -c %U:%G "$t/f1/$FLAGS_DIR/$FLAGS_NAME")" = root:root ] || fail "flags file not root:root"
    cmp -s "$here/chromium-flags.conf" "$t/f1/$FLAGS_DIR/$FLAGS_NAME" || fail "installed flags file is not the shipped one"
    [ "$(stat -c %a "$t/f1/$FLAGS_DIR")" = 755 ] || fail "flags folder is not 0755"
    install_flags "$t/f1" "$here/chromium-flags.conf"; [ "$(ls "$t/f1/$FLAGS_DIR" | wc -l)" = 1 ] || fail "a second flags run left something behind"
    # Atomic (R3-2): while `install` runs, the old file is still whole at the destination and the new
    # bytes go to a hidden temp beside it; a failing install leaves the old file and no temp behind.
    mkdir -p "$t/fakebin"
    cat > "$t/fakebin/install" <<'FAKEINSTALL'
#!/bin/sh
for a; do last="$a"; done
echo "$last" >> "$ATOMIC_LOG"
[ "$last" != "$ATOMIC_DEST" ] || { echo "install wrote the destination itself" >> "$ATOMIC_LOG"; }
[ -f "$ATOMIC_DEST" ] && cmp -s "$ATOMIC_DEST" "$ATOMIC_OLD" || echo "destination was not whole during install" >> "$ATOMIC_LOG"
case "$last" in */.yantrik.*) ;; *) echo "temp is not hidden" >> "$ATOMIC_LOG" ;; esac
[ -z "${ATOMIC_FAIL:-}" ] || { echo partial > "$last"; exit 1; }
exec /usr/bin/install "$@"
FAKEINSTALL
    chmod +x "$t/fakebin/install"
    mkdir -p "$t/a1/$FLAGS_DIR" "$t/a1/$DIR"
    printf '# old\n%s\n' "$FLAGS_LINE" > "$t/a1/$FLAGS_DIR/$FLAGS_NAME"; cp "$t/a1/$FLAGS_DIR/$FLAGS_NAME" "$t/atomic.old"
    printf '{"HomepageLocation":"https://old.example"}\n' > "$t/a1/$DIR/$NAME"; cp "$t/a1/$DIR/$NAME" "$t/atomic.polold"
    : > "$t/atomic.log"
    ( PATH="$t/fakebin:$PATH" ATOMIC_LOG="$t/atomic.log" ATOMIC_DEST="$t/a1/$FLAGS_DIR/$FLAGS_NAME" ATOMIC_OLD="$t/atomic.old" \
        install_flags "$t/a1" "$here/chromium-flags.conf" ) || fail "the flags install with a wrapped install failed"
    [ -s "$t/atomic.log" ] || fail "the flags install did not go through install"
    [ "$(grep -vc '/\.yantrik\.' "$t/atomic.log")" = 0 ] || fail "the flags file was not written atomically: $(cat "$t/atomic.log")"
    cmp -s "$here/chromium-flags.conf" "$t/a1/$FLAGS_DIR/$FLAGS_NAME" || fail "the atomic flags install did not land the new file"
    [ "$(stat -c %a "$t/a1/$FLAGS_DIR/$FLAGS_NAME")" = 644 ] || fail "the atomic flags file is not 0644"
    [ "$(ls -A "$t/a1/$FLAGS_DIR" | wc -l)" = 1 ] || fail "the atomic flags install left a temp behind"
    cp "$t/atomic.old" "$t/a1/$FLAGS_DIR/$FLAGS_NAME"
    if ( PATH="$t/fakebin:$PATH" ATOMIC_FAIL=1 ATOMIC_LOG="$t/atomic.log" ATOMIC_DEST="$t/a1/$FLAGS_DIR/$FLAGS_NAME" ATOMIC_OLD="$t/atomic.old" \
        install_flags "$t/a1" "$here/chromium-flags.conf" 2>/dev/null ); then fail "a failing install did not fail the flags install"; fi
    cmp -s "$t/atomic.old" "$t/a1/$FLAGS_DIR/$FLAGS_NAME" || fail "a failing install damaged the old flags file"
    [ "$(ls -A "$t/a1/$FLAGS_DIR" | wc -l)" = 1 ] || fail "a failing flags install left a temp behind"
    # the same for the policy file
    : > "$t/atomic.log"
    ( PATH="$t/fakebin:$PATH" ATOMIC_LOG="$t/atomic.log" ATOMIC_DEST="$t/a1/$DIR/$NAME" ATOMIC_OLD="$t/atomic.polold" \
        install_policy "$t/a1" "$here/chromium-managed-policy.json" ) || fail "the policy install with a wrapped install failed"
    [ -s "$t/atomic.log" ] && [ "$(grep -vc '/\.yantrik\.' "$t/atomic.log")" = 0 ] || fail "the policy file was not written atomically: $(cat "$t/atomic.log")"
    cmp -s "$here/chromium-managed-policy.json" "$t/a1/$DIR/$NAME" || fail "the atomic policy install did not land the new file"
    [ "$(ls -A "$t/a1/$DIR" | wc -l)" = 1 ] || fail "the policy install left a temp behind"
    mkdir -p "$t/f2/etc" "$t/f2/elsewhere"; ln -s "$t/f2/elsewhere" "$t/f2/$FLAGS_DIR"
    if install_flags "$t/f2" "$here/chromium-flags.conf" 2>/dev/null; then fail "a symlinked flags folder was written through"; fi
    [ -z "$(ls "$t/f2/elsewhere")" ] || fail "the flags file was written through a symlinked folder"
    mkdir -p "$t/f3/$FLAGS_DIR"; chmod 0777 "$t/f3/$FLAGS_DIR"
    if install_flags "$t/f3" "$here/chromium-flags.conf" 2>/dev/null; then fail "a world-writable flags folder was used"; fi
    mkdir -p "$t/f4/$FLAGS_DIR"; ln -s "$t/mine.before" "$t/f4/$FLAGS_DIR/$FLAGS_NAME"
    if install_flags "$t/f4" "$here/chromium-flags.conf" 2>/dev/null; then fail "a symlink in the flags file's place was used"; fi
    cmp -s "$t/mine.before" "$t/root/$DIR/mine.json" || fail "written through a symlinked flags file"
    # The command line: --flags installs it, a bad file is refused, and without --flags nothing is made.
    mkdir -p "$t/f5"; sh "$0" "$t/f5" "$here/chromium-managed-policy.json" --flags "$here/chromium-flags.conf"
    [ -f "$t/f5/$FLAGS_DIR/$FLAGS_NAME" ] || fail "--flags did not install the flags file"
    mkdir -p "$t/f6"; sh "$0" "$t/f6" "$here/chromium-managed-policy.json"
    [ ! -e "$t/f6/$FLAGS_DIR" ] || fail "the flags file was installed without --flags"
    mkdir -p "$t/f8"; sh "$0" "$t/f8" --flags "$here/chromium-flags.conf"
    [ -f "$t/f8/$FLAGS_DIR/$FLAGS_NAME" ] && [ ! -e "$t/f8/$DIR" ] || fail "--flags alone did not install only the flags file"
    if sh "$0" "$t/f7" "$here/chromium-managed-policy.json" --flags "$t/bad.conf" 2>/dev/null; then fail "a bad flags file was installed"; fi
    [ ! -e "$t/f7/$FLAGS_DIR/$FLAGS_NAME" ] || fail "a bad flags file left a file"
    # Folders that are not ours are refused, and nothing is written through them.
    mkdir -p "$t/l/etc/chromium/policies" "$t/l/elsewhere"
    ln -s "$t/l/elsewhere" "$t/l/etc/chromium/policies/managed"
    if install_policy "$t/l" "$here/chromium-managed-policy.json" 2>/dev/null; then fail "a symlinked folder was written through"; fi
    [ -z "$(ls "$t/l/elsewhere")" ] || fail "the policy was written through a symlink"
    mkdir -p "$t/l2/etc/chromium/policies/managed"; chmod 0777 "$t/l2/etc/chromium/policies/managed"
    if install_policy "$t/l2" "$here/chromium-managed-policy.json" 2>/dev/null; then fail "a world-writable folder was used"; fi
    [ "$(stat -c %a "$t/l2/etc/chromium/policies/managed")" = 777 ] || fail "a folder that is not ours was re-moded"
    if [ "$(id -u)" = 0 ]; then
        mkdir -p "$t/l3/etc/chromium/policies/managed"; chown 1000:1000 "$t/l3/etc/chromium/policies/managed"
        if install_policy "$t/l3" "$here/chromium-managed-policy.json" 2>/dev/null; then fail "a folder of another account was used"; fi
        [ "$(stat -c %u "$t/l3/etc/chromium/policies/managed")" = 1000 ] || fail "a folder of another account was re-owned"
    else
        echo "  skip: a folder owned by another account (needs root to make one)"
    fi
    mkdir -p "$t/l4/etc/chromium/policies/managed"; ln -s "$t/mine.before" "$t/l4/etc/chromium/policies/managed/$NAME"
    if install_policy "$t/l4" "$here/chromium-managed-policy.json" 2>/dev/null; then fail "a symlink in the file's place was used"; fi
    cmp -s "$t/mine.before" "$t/root/$DIR/mine.json" || fail "a person's file changed"
    mkdir -p "$t/l5"; install_policy "$t/l5" "$here/chromium-managed-policy.json"
    [ "$(stat -c %a "$t/l5/etc" "$t/l5/$DIR")" = "755
755" ] || fail "made folders are not 0755"
    # Every path that makes a machine calls this script (never a copy of its steps).
    for f in build-debian-iso.sh build-image.sh; do
        [ ! -f "$here/$f" ] || grep -qF 'stage-chromium-policy.sh' "$here/$f" || fail "$f does not install the policy"
        [ ! -f "$here/$f" ] || grep -qF -e '--flags' "$here/$f" || fail "$f does not install the flags file"
    done
    [ ! -f "$here/build-debian-iso.sh" ] || ! grep -qF 'etc/chromium.d' "$here/build-debian-iso.sh" || fail "build-debian-iso.sh installs the flags file itself, not through the one step"
    [ ! -f "$here/yantrik-update" ] || [ "$(grep -cE '^[[:space:]]*reconcile_chromium_flags[[:space:]]*(\|\||$)' "$here/yantrik-update")" -ge 2 ] || fail "yantrik-update reconcile does not install the flags file"
    [ ! -f "$here/build-release.sh" ] || grep -qF 'yantrik-chromium-flags.conf' "$here/build-release.sh" || fail "the release bundle does not ship the flags file"
    [ ! -f "$here/yantrik-update" ] || { grep -qF 'stage-chromium-policy.sh' "$here/yantrik-update" \
        && grep -qE '^[[:space:]]*reconcile_chromium_policy[[:space:]]*(\|\||$)' "$here/yantrik-update"; } \
        || fail "yantrik-update reconcile does not install the policy"
    [ ! -f "$here/build-release.sh" ] || { grep -qF 'stage-chromium-policy.sh' "$here/build-release.sh" \
        && grep -qE 'sha256sum .* chromium/\*' "$here/build-release.sh"; } || fail "the release bundle does not ship and hash it"
    # The marker for an image: shipped sha256, file 0644, folder 0755 and ours alone.
    mkdir -p "$t/m/opt/yantrik"
    install_policy "$t/m" "$here/chromium-managed-policy.json"
    record_marker "$t/m" "$here/chromium-managed-policy.json" opt/yantrik/update-state/chromium-policy
    mkr="$t/m/opt/yantrik/update-state/chromium-policy"
    [ "$(cat "$mkr")" = "$(sha256sum "$here/chromium-managed-policy.json" | cut -d' ' -f1)" ] || fail "the marker does not hold the shipped sha256"
    [ "$(stat -c %a "$mkr")" = 644 ] && [ "$(stat -c %a "$t/m/opt/yantrik/update-state")" = 755 ] || fail "marker modes are not 0644/0755"
    [ "$(id -u)" != 0 ] || [ "$(stat -c %U "$mkr")" = root ] || fail "marker not root-owned"
    mkdir -p "$t/m2/opt/yantrik/update-state"; chmod 0777 "$t/m2/opt/yantrik/update-state"
    if record_marker "$t/m2" "$here/chromium-managed-policy.json" opt/yantrik/update-state/chromium-policy 2>/dev/null; then fail "a writable marker folder was used"; fi
    mkdir -p "$t/m3/opt/yantrik/update-state"; ln -s "$t/mine.before" "$t/m3/opt/yantrik/update-state/chromium-policy"
    if record_marker "$t/m3" "$here/chromium-managed-policy.json" opt/yantrik/update-state/chromium-policy 2>/dev/null; then fail "a symlinked marker was used"; fi
    cmp -s "$t/mine.before" "$t/root/$DIR/mine.json" || fail "written through a symlinked marker"
    for f in build-debian-iso.sh build-image.sh; do
        [ ! -f "$here/$f" ] || grep -qF 'update-state/chromium-policy' "$here/$f" || fail "$f does not record the marker"
    done
    echo "stage-chromium-policy selftest: all passed"
}

case "${1:-}" in
    selftest) selftest ;;
    ""|-h|--help) echo "usage: stage-chromium-policy.sh ROOT POLICY.json [MARKER] [--flags FLAGS.conf] | selftest" >&2; exit 2 ;;
    *) flags=""
       # --flags FILE may stand anywhere after ROOT and POLICY.json.
       n=0
       while [ $# -gt 0 ]; do
           if [ "$1" = --flags ]; then
               [ $# -ge 2 ] || { echo "stage-chromium-policy: --flags needs a file" >&2; exit 2; }
               flags="$2"; shift 2
           else
               n=$((n + 1)); eval "a$n=\$1"; shift
           fi
       done
       # ROOT --flags FILE alone is the flags file only (what `yantrik-update reconcile` runs when the policy is already in place).
       if [ $n -eq 1 ] && [ -n "$flags" ]; then install_flags "$a1" "$flags"; exit $?; fi
       { [ $n -eq 2 ] || [ $n -eq 3 ]; } || { echo "usage: stage-chromium-policy.sh ROOT POLICY.json [MARKER] [--flags FLAGS.conf]" >&2; exit 2; }
       install_policy "$a1" "$a2"
       [ -z "$flags" ] || install_flags "$a1" "$flags"
       [ $n -lt 3 ] || record_marker "$a1" "$a2" "$a3" ;;
esac
