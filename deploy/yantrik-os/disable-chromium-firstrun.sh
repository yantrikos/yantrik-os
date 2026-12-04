#!/bin/sh
# ═══════════════════════════════════════════════════════════════════════════════════════
# disable-chromium-firstrun.sh — no distribution bookmarks or first-run defaults (#1504)
# ═══════════════════════════════════════════════════════════════════════════════════════
#
#   sh disable-chromium-firstrun.sh ROOTFS     (as root; the ISO build runs it under sudo)
#   sh disable-chromium-firstrun.sh --live     (as root, on the running machine: `yantrik-update` runs it)
#   sh disable-chromium-firstrun.sh selftest
#
# Debian's chromium can carry first-run files (master_preferences / initial_preferences,
# initial_bookmarks.html) that put the distribution's links in the bookmarks bar. We ship none of
# them (the managed policy says the same on every start). Most builds have none, which is fine.
#   /etc/...  conffiles of the package: moved aside to NAME.yantrik-archived-DATE (not deleted: it is
#             the person's machine). dpkg does not bring back a conffile the admin removed, and
#             diverting a conffile renames a path dpkg tracks, which it handles badly.
#   /usr/...  owned by the package: a plain rm would be undone by the next chromium upgrade, so each
#             is diverted (dpkg-divert --local --rename), and an upgrade writes it to the diverted
#             name. After the divert, --truename must name the diverted path: if it does not, the
#             build fails, and the file is never removed in silence.
# --live is the same on the machine's own root. A file whose folder is a link (or not a folder) is
# left alone and said so: the machine's links are somebody's arrangement, and are never followed.
# On the live machine an /etc file is archived only when it is the one the chromium package ships.
set -eu

ETC_FILES="etc/chromium/master_preferences etc/chromium/initial_preferences etc/chromium/initial_bookmarks.html"
USR_FILES="usr/lib/chromium/master_preferences usr/lib/chromium/initial_preferences usr/lib/chromium/initial_bookmarks.html usr/share/chromium/initial_bookmarks.html"

# On the live machine only: the file's folder must be a real folder, not a link.
live_dir_ok() {
    [ -n "$live" ] || return 0
    d="$(dirname "$1")"
    { [ -d "$d" ] && [ ! -L "$d" ]; } && return 0
    echo "disable-chromium-firstrun: $d is not a plain folder; $1 left alone" >&2
    return 1
}

# On the live machine only: whether /$1 is the file Debian's chromium package ships (its conffile
# hash, from dpkg). A file the person wrote there, say their own initial_preferences, is theirs: it
# is left alone, on every update.
is_debians() {
    [ -n "$live" ] || return 0
    sum="$(md5sum -- "$root/$1" 2>/dev/null | cut -d' ' -f1)"
    [ -n "$sum" ] || return 1
    "$CHROOT" "$root" dpkg-query -W -f='${Conffiles}\n' chromium 2>/dev/null \
        | awk -v p="/$1" -v s="$sum" '$1 == p && $2 == s { f = 1 } END { exit !f }' && return 0
    echo "disable-chromium-firstrun: /$1 is not the file the chromium package ships; left alone" >&2
    return 1
}

disable_firstrun() {
    live="" stamp="$(date +%Y%m%d)"
    if [ "$1" = --live ]; then
        # YANTRIK_FAKE_NONROOT: a selftest can only make this stricter (it ignores the fake-chroot allowance)
        if [ -n "${YANTRIK_FAKE_NONROOT:-}" ] || { [ "$(id -u)" != 0 ] && [ -z "${YANTRIK_CHROOT:-}" ]; }; then
            echo "disable-chromium-firstrun: --live needs root" >&2; return 1
        fi
        live=1 root="${YANTRIK_LIVE_ROOT:-}"
    else
        root="${1%/}"
        # never the machine we are running on: ROOTFS must not resolve to /
        [ "$(realpath -- "${root:-/}")" != / ] || { echo "disable-chromium-firstrun: refusing: ROOTFS resolves to /" >&2; return 1; }
    fi
    # a variable only so the selftest can name a fake chroot
    CHROOT="${YANTRIK_CHROOT:-chroot}"
    [ -z "$live" ] || [ -n "${YANTRIK_CHROOT:-}" ] || root=/   # chroot / is the machine itself
    for f in $ETC_FILES; do
        if [ -e "$root/$f" ] || [ -L "$root/$f" ]; then
            live_dir_ok "$root/$f" || continue
            is_debians "$f" || continue
            dest="/$f.yantrik-archived-$stamp"
            [ ! -e "$root$dest" ] && [ ! -L "$root$dest" ] || dest="$dest.$$"
            echo "   - moving distribution first-run file /$f aside to $dest"
            # inside the chroot, so a link in the rootfs resolves within it and never to the host
            "$CHROOT" "$root" mv -fT -- "/$f" "$dest" \
                || { echo "disable-chromium-firstrun: could not move /$f aside" >&2; return 1; }
        fi
    done
    for f in $USR_FILES; do
        if [ -e "$root/$f" ] || [ -L "$root/$f" ]; then
            live_dir_ok "$root/$f" || continue
            echo "   - disabling distribution first-run file /$f"
            "$CHROOT" "$root" dpkg-divert --local --rename --divert "/$f.yantrik-disabled" --add "/$f" >/dev/null \
                || { echo "disable-chromium-firstrun: could not divert /$f" >&2; return 1; }
            truename="$("$CHROOT" "$root" dpkg-divert --truename "/$f")"
            [ "$truename" = "/$f.yantrik-disabled" ] \
                || { echo "disable-chromium-firstrun: dpkg would write chromium's /$f to $truename, not the diverted name" >&2; return 1; }
            [ ! -e "$root/$f" ] || { echo "disable-chromium-firstrun: /$f is still there after the divert" >&2; return 1; }
        fi
    done
}

selftest() {
    t="$(mktemp -d)"; trap 'rm -rf "$t"' EXIT
    here="$(cd "$(dirname "$0")" && pwd)"
    fail() { echo "disable-chromium-firstrun selftest: $*" >&2; exit 1; }
    # A fake chroot that runs a fake dpkg-divert: --add renames the file (and keeps a list), --truename
    # answers the diverted name for diverted files. FAKE_TRUENAME_WRONG makes --truename answer the original.
    cat > "$t/chroot" <<'FAKE'
#!/bin/sh
root="$1"; shift
if [ "$1" = dpkg-query ]; then cat "$root/../conffiles" 2>/dev/null; exit 0; fi
if [ "$1" = rm ] || [ "$1" = mv ]; then
    # like the real chroot: an absolute link in the rootfs resolves inside the rootfs
    exec python3 -I -c '
import os,sys
root,path=sys.argv[1],sys.argv[4]
mv=sys.argv[2]=="mv"
if mv: path=sys.argv[5]
def res(p,depth=0):
    cur=root
    for c in [x for x in p.split("/") if x]:
        n=os.path.join(cur,c)
        if os.path.islink(n) and depth<20:
            t=os.readlink(n)
            n=res(t,depth+1) if t.startswith("/") else os.path.normpath(os.path.join(cur,t))
        cur=n
    return cur
d=res(os.path.dirname(path))
f=os.path.join(d,os.path.basename(path))
if mv:
    dd=res(os.path.dirname(sys.argv[6])); os.execvp("mv",["mv",sys.argv[3],"--",f,os.path.join(dd,os.path.basename(sys.argv[6]))])
elif os.path.lexists(f): os.unlink(f)
' "$root" "$@"
fi
[ "$1" = dpkg-divert ] || exit 99
shift
echo "dpkg-divert $*" >> "$root/../divert.log"
case "$*" in
  *--truename*) for a; do :; done
                if grep -qxF "$a" "$root/../diverted" 2>/dev/null && [ -z "${FAKE_TRUENAME_WRONG:-}" ]; then echo "$a.yantrik-disabled"; else echo "$a"; fi ;;
  *--add*) for a; do :; done
           echo "$a" >> "$root/../diverted"
           [ -n "${FAKE_DIVERT_NOMOVE:-}" ] || mv "$root$a" "$root$a.yantrik-disabled"
           [ -z "${FAKE_DIVERT_FAILS:-}" ] || exit 2 ;;
esac
FAKE
    chmod +x "$t/chroot"
    mk() { # mk NAME: a rootfs with every first-run file
        mkdir -p "$t/$1/rootfs"; r="$t/$1/rootfs"
        for f in $ETC_FILES $USR_FILES; do mkdir -p "$r/$(dirname "$f")"; echo x > "$r/$f"; done
        mkdir -p "$r/etc/chromium/policies/managed"; echo '{}' > "$r/etc/chromium/policies/managed/mine.json"
    }
    mk a; r="$t/a/rootfs"
    YANTRIK_CHROOT="$t/chroot" disable_firstrun "$r" >/dev/null || fail "a normal run failed"
    for f in $ETC_FILES; do
        [ ! -e "$r/$f" ] || fail "/$f is still there"
        [ ! -e "$r/$f.yantrik-disabled" ] || fail "/$f was diverted, not moved aside (a conffile)"
        [ "$(find "$(dirname "$r/$f")" -name "$(basename "$f").yantrik-archived-*" | wc -l)" = 1 ] || fail "/$f was not archived under a dated name"
    done
    for f in $USR_FILES; do
        [ ! -e "$r/$f" ] || fail "/$f is still there"
        [ -e "$r/$f.yantrik-disabled" ] || fail "/$f was not diverted"
    done
    grep -q 'etc/' "$t/a/divert.log" && fail "dpkg-divert was run on an /etc conffile"
    [ "$(grep -c -e '--add' "$t/a/divert.log")" = 4 ] || fail "not every /usr file was diverted"
    [ "$(grep -c -e '--truename' "$t/a/divert.log")" = 4 ] || fail "the divert was not checked with --truename"
    [ -f "$r/etc/chromium/policies/managed/mine.json" ] || fail "a person's policy was touched"
    # a build with none of these files is the good case
    mkdir -p "$t/b/rootfs"; YANTRIK_CHROOT="$t/chroot" disable_firstrun "$t/b/rootfs" >/dev/null || fail "a rootfs with no first-run files failed"
    [ ! -e "$t/b/divert.log" ] || fail "dpkg-divert was run with nothing to divert"
    # a failing divert fails the build; the file is not removed in silence
    mk c
    if FAKE_DIVERT_FAILS=1 YANTRIK_CHROOT="$t/chroot" disable_firstrun "$t/c/rootfs" >/dev/null 2>&1; then fail "a failing dpkg-divert did not fail"; fi
    # the same, where the divert took effect and only its status failed: still a failure
    mk e
    if FAKE_DIVERT_FAILS=1 YANTRIK_CHROOT="$t/chroot" disable_firstrun "$t/e/rootfs" >/dev/null 2>&1; then fail "a dpkg-divert that exits non-zero did not fail"; fi
    # a divert that reports success but leaves the file in place fails
    mk g
    if FAKE_DIVERT_NOMOVE=1 YANTRIK_CHROOT="$t/chroot" disable_firstrun "$t/g/rootfs" >/dev/null 2>&1; then fail "a file left in place after the divert did not fail"; fi
    # a truename that does not name the diverted path fails
    mk d
    if FAKE_TRUENAME_WRONG=1 YANTRIK_CHROOT="$t/chroot" disable_firstrun "$t/d/rootfs" >/dev/null 2>&1; then fail "a wrong --truename did not fail"; fi
    # a link in the rootfs that points out of it: the host's file is left alone
    mk h; mkdir -p "$t/h/host/etc/chromium"; echo keep > "$t/h/host/etc/chromium/master_preferences"
    rm -rf "$t/h/rootfs/etc/chromium"; ln -s "$t/h/host/etc/chromium" "$t/h/rootfs/etc/chromium"
    YANTRIK_CHROOT="$t/chroot" disable_firstrun "$t/h/rootfs" >/dev/null 2>&1 || true
    [ -f "$t/h/host/etc/chromium/master_preferences" ] || fail "a link out of the rootfs let the removal delete a host file"
    # --live: the same on the machine's own root (a scratch one here). The files are archived with their
    # content kept; a second run has nothing to do; a folder that is a link is not followed.
    # (every --live call below names the scratch root and the fake chroot: no test acts on the real /)
    conf() { # conf NAME: the chromium package's conffile list for the fake dpkg-query: the files as mk wrote them
        sum="$(printf 'x\n' | md5sum | cut -d' ' -f1)"; : > "$t/$1/conffiles"
        for f in $ETC_FILES; do printf ' /%s %s\n' "$f" "$sum" >> "$t/$1/conffiles"; done
    }
    live() { # live NAME [more env]: --live on that scratch root
        YANTRIK_LIVE_ROOT="$t/$1/rootfs" YANTRIK_CHROOT="$t/chroot" disable_firstrun --live
    }
    mk l; r="$t/l/rootfs"; conf l
    live l >/dev/null || fail "a live run failed"
    [ ! -e "$r/etc/chromium/master_preferences" ] && [ "$(cat "$r"/etc/chromium/master_preferences.yantrik-archived-* | head -n 1)" = x ] || fail "a live run did not archive the file with its content"
    [ -f "$r/etc/chromium/policies/managed/mine.json" ] || fail "a live run touched a person's policy"
    live l >/dev/null || fail "a second live run failed"
    [ "$(find "$r/etc/chromium" -maxdepth 1 -name '*archived*' | wc -l)" = 3 ] || fail "a second live run archived again"
    # a file the person wrote (not the package's content) is left alone, on every update
    mk o; r="$t/o/rootfs"; conf o; echo mine > "$r/etc/chromium/initial_preferences"
    live o >/dev/null 2>&1 || fail "a live run with a person's own file failed"
    live o >/dev/null 2>&1 || fail "a second live run with a person's own file failed"
    [ "$(cat "$r/etc/chromium/initial_preferences")" = mine ] || fail "a person's own initial_preferences was moved aside"
    [ "$(find "$r/etc/chromium" -name 'initial_preferences.yantrik-archived-*' | wc -l)" = 0 ] || fail "a person's own initial_preferences was archived"
    [ ! -e "$r/etc/chromium/master_preferences" ] || fail "the package's own file next to a person's was not archived"
    # no conffile list at all (dpkg cannot say): nothing in /etc is moved
    mk q; r="$t/q/rootfs"; live q >/dev/null 2>&1 || true
    [ -f "$r/etc/chromium/master_preferences" ] || fail "an /etc file was moved with no conffile list to say it is the package's"
    # the dated name is taken already: the fallback name is used, and the taken one keeps its content
    mk n; r="$t/n/rootfs"; conf n; echo old > "$r/etc/chromium/master_preferences.yantrik-archived-$(date +%Y%m%d)"
    live n >/dev/null || fail "a live run with the dated name taken failed"
    [ "$(cat "$r/etc/chromium/master_preferences.yantrik-archived-$(date +%Y%m%d)")" = old ] || fail "an earlier archive was overwritten"
    [ "$(find "$r/etc/chromium" -name 'master_preferences.yantrik-archived-*' | wc -l)" = 2 ] || fail "the collision fallback name was not used"
    # ... and where the fallback name is a folder, the file is not moved into it (mv -T)
    mk k; r="$t/k/rootfs"; conf k; arch="master_preferences.yantrik-archived-$(date +%Y%m%d)"
    echo old > "$r/etc/chromium/$arch"; mkdir -p "$r/etc/chromium/$arch.$$"
    live k >/dev/null 2>&1 || true
    [ -z "$(find "$r/etc/chromium/$arch.$$" -type f 2>/dev/null)" ] || fail "mv put the file into a folder that has the archive's name"
    # --live without root is refused (the test says it is not root; a real root would pass the check)
    mk r2; r="$t/r2/rootfs"; conf r2
    if YANTRIK_FAKE_NONROOT=1 YANTRIK_LIVE_ROOT="$r" YANTRIK_CHROOT="$t/chroot" disable_firstrun --live >/dev/null 2>&1; then fail "--live without root was accepted"; fi
    [ -f "$r/etc/chromium/master_preferences" ] || fail "--live without root moved a file"
    # --live never follows a folder that is a link. The link points at a folder the fake chroot can
    # reach (../elsewhere inside the root), so a run that did follow it WOULD move the file.
    mk m; r="$t/m/rootfs"; conf m; mkdir -p "$r/elsewhere/chromium"; echo x > "$r/elsewhere/chromium/master_preferences"
    rm -rf "$r/etc/chromium"; ln -s ../elsewhere/chromium "$r/etc/chromium"
    lout="$(live m 2>&1)"; lrc=$?
    [ "$lrc" = 0 ] || fail "--live with a linked folder returned $lrc, not 0"
    case "$lout" in *"is not a plain folder"*) ;; *) fail "--live did not say the folder is not a plain folder: $lout" ;; esac
    [ -f "$r/elsewhere/chromium/master_preferences" ] && [ "$(ls "$r/elsewhere/chromium")" = master_preferences ] || fail "--live followed a folder that is a link"
    # ROOTFS that resolves to / (or a link to it) is refused
    if YANTRIK_CHROOT="$t/chroot" disable_firstrun / >/dev/null 2>&1; then fail "ROOTFS=/ was accepted"; fi
    ln -s / "$t/rootlink"
    if YANTRIK_CHROOT="$t/chroot" disable_firstrun "$t/rootlink" >/dev/null 2>&1; then fail "ROOTFS linking to / was accepted"; fi
    # the ISO build runs this script
    [ ! -f "$here/build-debian-iso.sh" ] || grep -qF 'disable-chromium-firstrun.sh' "$here/build-debian-iso.sh" || fail "build-debian-iso.sh does not run it"
    echo "disable-chromium-firstrun selftest: all passed"
}

case "${1:-}" in
    selftest) selftest ;;
    ""|-h|--help) echo "usage: disable-chromium-firstrun.sh ROOTFS | --live | selftest" >&2; exit 2 ;;
    *) [ $# -eq 1 ] || { echo "usage: disable-chromium-firstrun.sh ROOTFS" >&2; exit 2; }
       disable_firstrun "$1" ;;
esac
