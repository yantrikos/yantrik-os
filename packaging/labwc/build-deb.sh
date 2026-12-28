#!/bin/bash
# Build Yantrik's labwc: the labwc Debian has now plus debian-patches/, versioned as Debian's
# with `yantrik<REVISION>` appended (0.8.3-1 → 0.8.3-1yantrik2). That sorts above the Debian build it was
# made from and below any later one, so a Debian security fix replaces it on a machine (the
# updater never holds it or puts it back), and the next build patches that fix in turn.
# Run as root in a Debian 13 (trixie) system with deb-src enabled (the labwc-build container on
# node2, or a debian:trixie CI job). Prints the path of the .deb it built; fails, saying so, when
# the patch no longer applies to Debian's labwc.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="${1:-/tmp/labwc-yantrik}"
export DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8
apt-get update -qq
apt-get build-dep -y -qq labwc >/dev/null
# The binary version apt would install (trixie-security's, when it has one), and the source
# behind it. A binNMU (+b1) has the same source, so it is the binary version that ours extends.
BINARY="$(apt-cache policy labwc | sed -n 's/^ *Candidate: //p')"
[ -n "$BINARY" ] && [ "$BINARY" != "(none)" ] || { echo "no labwc in this system's apt sources" >&2; exit 1; }
# Raised by one whenever debian-patches/ changes, so a machine with the last build installs the
# new one (the updater installs a version it does not have). It still sorts below any later
# Debian build: 0.8.3-1yantrik4 < 0.8.3-1+deb13u1.
REVISION=28
# Our patches, in the order debian-patches/series gives (the locator builds on the switcher's
# shared launch and capture code). Every .patch there must be listed exactly once, so a patch is
# never left out of a build, or applied twice, without failing it.
mapfile -t PATCHES < <(grep -v '^[[:space:]]*\(#\|$\)' "$HERE/debian-patches/series")
listed="$(printf '%s\n' "${PATCHES[@]}" | sort)"
present="$(cd "$HERE/debian-patches" && ls -1 -- *.patch | sort)"
[ "$listed" = "$present" ] && [ "$(printf '%s\n' "$listed" | uniq -d)" = "" ] || {
  echo "debian-patches/series must list each .patch in debian-patches/ exactly once" >&2; exit 1; }
OURS="${BINARY}yantrik${REVISION}"
rm -rf "$WORK" && mkdir -p "$WORK" && cd "$WORK"
apt-get source -qq labwc >/dev/null 2>&1
cd labwc-*/
SOURCE="$(dpkg-parsechangelog -S Version)"
case "$BINARY" in
  "$SOURCE"|"$SOURCE"+b[0-9]*) ;;
  *) echo "labwc's binary $BINARY is not built from the source apt fetched ($SOURCE)" >&2; exit 1 ;;
esac
# Debian ships labwc with no patches of its own, so the directory may not exist yet.
mkdir -p debian/patches
for p in "${PATCHES[@]}"; do
  cp "$HERE/debian-patches/$p" debian/patches/
  printf '%s\n' "$p" >> debian/patches/series
done
# Apply our patches in the unpacked tree (dpkg-source applied Debian's own on unpack). --batch:
# a patch that does not fit is a failed build, never a question.
while read -r p; do
  case "$p" in
    yantrik-*) patch -p1 --forward --batch --quiet < "debian/patches/$p" \
      || { echo "$p no longer applies to Debian's labwc $SOURCE: the patch needs porting" >&2; exit 1; } ;;
  esac
done < debian/patches/series
# The entry takes Debian's own last date, not dch's "now": dpkg takes SOURCE_DATE_EPOCH from the
# changelog, so two builds of the same patch on the same Debian labwc and toolchain are the same
# bytes. Anyone can rebuild and compare; what a machine trusts is the bundle's root-files list,
# like every other binary it ships.
STAMP="$(dpkg-parsechangelog -S Date)"
{
  printf 'labwc (%s) trixie; urgency=medium\n\n' "$OURS"
  printf '  * Add an external window switcher renderer (zlabwc_window_switcher_renderer_v1)\n'
  printf '    for Yantrik OS Alt+Tab (yantrikos/yantrik-os#872).\n'
  printf '  * Add a window locator (zyantrik_window_locator_v1) for Yantrik OS Y Anywhere:\n'
  printf '    which window is at a point or focused, and a picture of it, for one\n'
  printf '    launched client.\n'
  printf '  * Locator (1yantrik4): its own connection is offered only an allow list of globals,\n'
  printf '    and a window with no app id counts as private (yantrikos/yantrik-os#1459).\n'
  printf '  * Locator (1yantrik5): YantrikLocate counts only from a keybind on a physical\n'
  printf '    keyboard; xdg_wm_base is no longer offered to the locator client.\n'
  printf '  * Locator (1yantrik6): a keybind released on another keyboard keeps the physical\n'
  printf '    flag of the keyboard that pressed it; refusals are logged at most once a second.\n'
  printf '  * Locator (1yantrik7): at answers with a window only when the button press that began\n'
  printf '    the drag came from a physical pointer, not one made through the virtual-pointer\n'
  printf '    manager; otherwise none/no_gesture, logged (yantrikos/yantrik-os#1466).\n'
  printf '  * Locator (1yantrik8): protocol version 2 says why a gesture was refused: at answers\n'
  printf '    none/not_physical for a drag that was not physical, and a refused event with\n'
  printf '    virtual_keyboard follows YantrikLocate from a virtual keyboard. Version 1 clients\n'
  printf '    get no_gesture as before; no window is named (yantrikos/yantrik-os#1479).\n'
  printf '  * Locator (1yantrik9): the refused event has its own once-a-second timestamp, apart\n'
  printf '    from the log of menu, mousebind and window-rule refusals (yantrikos/yantrik-os#1483).\n'
  printf '  * Locator (1yantrik10): protocol version 3 adds a client event, the pid of the window'"'"'s\n'
  printf '    Wayland client, sent before its window event and last in the interface so the\n'
  printf '    opcodes of version 1 and 2 are unchanged (yantrikos/yantrik-os#1498).\n'
  printf '  * Motion (1yantrik13): First light window choreography (yantrikos/yantrik-os#1724):\n'
  printf '    open 320, close 260, focus 240 and box 180 ms on the score curves; a one-use launch\n'
  printf '    origin (zyantrik_launch_origin_v1, offered only to the connection labwc makes for -s);\n'
  printf '    every picture cleared on unmap, lock, inactive session, failed capture, output loss\n'
  printf '    and reconfigure; the shell may ask for a lower tier (motion-request).\n'
  printf '  * Motion (1yantrik14): keep pixman minimise clear of focus work, start it on the\n'
  printf '    first output frame and forget saved slowdowns across shell installs (#1769).\n'
  printf '  * Keep the startup desktop visible on every minimize path (#1790).\n'
  printf '  * Stagger new app windows and keep ordinary focus changes still (#1795).\n'
  printf '  * Voice (1yantrik17) sends a physical shortcut only to the startup client (#1786).\n'
  printf '  * Mind View (1yantrik18) finishes pending frames while hidden (#1816).\n'
  printf '  * Chat (1yantrik28): keep the original size through focus and fullscreen changes (#2059).\n'
  printf '  * Chat (1yantrik27): restore slow clients, snaps and manual placements (#2059).\n'
  printf '  * Chat (1yantrik26): put untouched ordinary windows back on close (#2059).\n'
  printf '  * Chat (1yantrik25): open Super+K beside the front app without hiding it (#2059).\n'
  printf '  * Title bars (1yantrik24): corners, title and buttons stay after a window has come up.\n'
  printf '  * Chat and keyboard focus (1yantrik22): leave the panel its space and keyboard on a chat launch (#2059).\n'
  printf '  * Chat (1yantrik23): follow the panel width when deciding whether to raise the shell (#2059).\n'
  printf '  * Voice (1yantrik19): launch origin protocol 3 tells the startup client when the push-to-talk\n'
  printf '    key goes down and comes up (voice_down, voice_up); every down is followed by one up,\n'
  printf '    also on a lock, a lost keyboard, a reconfigure and shutdown. Version 2 clients get the\n'
  printf '    one voice event as before (#1952). At logout, forget the held key binding before the\n'
  printf '    bindings are freed (a use after free of labwc 0.8.3).\n\n'
  printf ' -- Yantrik OS <dev@yantrikos.com>  %s\n\n' "$STAMP"
  cat debian/changelog
} > debian/changelog.new
mv debian/changelog.new debian/changelog
SOURCE_DATE_EPOCH="$(date -d "$STAMP" +%s)"
export SOURCE_DATE_EPOCH
DEB_BUILD_OPTIONS="nocheck parallel=$(nproc)" dpkg-buildpackage -us -uc -b >"$WORK/build.log" 2>&1 \
  || { tail -30 "$WORK/build.log"; exit 1; }
ls "$WORK/labwc_${OURS}_amd64.deb"
