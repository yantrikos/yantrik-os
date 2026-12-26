#!/bin/sh
# ═══════════════════════════════════════════════════════════════════════════════════════
# stage-grub-theme.sh DEST [FONT-DIR] — the boot menu's theme, with fonts that draw it
# ═══════════════════════════════════════════════════════════════════════════════════════
#
# Puts grub-theme/ into DEST (theme.txt, the Yantrik icon, the chosen entry's box) and makes the
# fonts theme.txt names with grub-mkfont from DejaVu Sans in FONT-DIR (the build host's
# fonts-dejavu-core by default; build-debian-iso.sh passes the image's own). build-debian-iso.sh
# stages it into the image at /usr/share/yantrik/grub-theme; the live image's menu is a copy of
# that, and both installers copy it to the installed machine's /boot/grub/themes/yantrik.
#
# It fails, rather than leaving a menu of missing-glyph boxes, when a font cannot be made, when
# theme.txt names a font it did not make, or when theme.txt uses a character outside the ranges
# the fonts carry. `stage-grub-theme.sh selftest` stages into a scratch directory, checks the
# result, and holds every boot menu entry the build writes to ASCII.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
SRC="$HERE/grub-theme"
ICON="$HERE/../../brand/yantrik-icon-128.png"
# What the fonts carry: Latin (names in Western and Central European languages), general
# punctuation (dashes, quotes), arrows (the hint under the menu), box drawing (GRUB's own editor
# and command line, which use the terminal font), and the replacement character.
RANGES="0x20-0x7E,0xA0-0x17F,0x2010-0x206F,0x2190-0x21FF,0x2500-0x259F,0xFFFD-0xFFFD"
# file:size, one font per name theme.txt uses ("DejaVu Sans Regular 16" and so on).
FONTS="DejaVuSans.ttf:16 DejaVuSans.ttf:20 DejaVuSans-Bold.ttf:28"

stage() { # dest font-dir
    dest="$1"; fonts="$2"
    mkfont="$(command -v grub-mkfont || command -v grub2-mkfont || true)"
    [ -n "$mkfont" ] || { echo "stage-grub-theme: grub-mkfont is missing (package grub-common)" >&2; return 1; }
    mkdir -p "$dest"
    cp "$SRC/theme.txt" "$dest/"
    cp "$ICON" "$dest/icon.png"
    # The chosen entry's box: the accent (#8fb4e3) at about 16% over the ground (#0e1018), with a
    # 2 px edge of the accent itself on its left. Drawn here, flat colours needing no image file.
    python3 - "$dest" <<'PY' || return 1
import struct, sys, zlib
def png(path, w, h, rgba):
    rows = b"".join(b"\x00" + bytes(rgba) * w for _ in range(h))
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))
png(sys.argv[1] + "/select_c.png", 8, 8, (0x22, 0x2C, 0x3D, 0xFF))
png(sys.argv[1] + "/select_w.png", 2, 8, (0x8F, 0xB4, 0xE3, 0xFF))
PY
    for f in $FONTS; do
        ttf="$fonts/${f%%:*}"; size="${f##*:}"
        [ -f "$ttf" ] || { echo "stage-grub-theme: no $ttf (package fonts-dejavu-core)" >&2; return 1; }
        out="$dest/$(basename "${ttf%.ttf}" | tr 'A-Z-' 'a-z_')_$size.pf2"
        "$mkfont" -s "$size" -r "$RANGES" -o "$out" "$ttf" \
            || { echo "stage-grub-theme: grub-mkfont failed on $ttf at $size" >&2; return 1; }
    done
    check "$dest"
}

# Every font theme.txt names is one of the fonts made here (a .pf2 carries its name as text), and
# every character it writes is in the ranges they carry.
check() { # dest
    names="$(sed -n 's/.*font[-_a-z]*[[:space:]]*[:=][[:space:]]*"\([^"]*\)".*/\1/p' "$1/theme.txt" | sort -u)"
    [ -n "$names" ] || { echo "stage-grub-theme: theme.txt names no font" >&2; return 1; }
    # Explicit returns throughout: called as `if check`, set -e does not stop it.
    old_ifs="$IFS"; IFS='
'
    for name in $names; do
        found=""
        for pf2 in "$1"/*.pf2; do
            grep -aqF "$name" "$pf2" && { found=1; break; }
        done
        [ -n "$found" ] || { IFS="$old_ifs"; echo "stage-grub-theme: theme.txt names \"$name\", which no font here is" >&2; return 1; }
    done
    IFS="$old_ifs"
    python3 - "$1/theme.txt" "$RANGES" <<'PY' || return 1
import sys
text = open(sys.argv[1], encoding="utf-8").read()
ranges = [tuple(int(x, 16) for x in r.split("-")) if "-" in r else (int(r, 16),) * 2 for r in sys.argv[2].split(",")]
outside = sorted({c for c in text if c not in "\n\t" and not any(lo <= ord(c) <= hi for lo, hi in ranges)})
if outside:
    sys.exit("stage-grub-theme: theme.txt uses characters the fonts do not carry: %r" % outside)
PY
}

if [ "${1:-}" = selftest ]; then
    T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
    stage "$T/theme" "${2:-/usr/share/fonts/truetype/dejavu}"
    for f in theme.txt icon.png select_c.png dejavusans_16.pf2 dejavusans_20.pf2 dejavusans_bold_28.pf2; do
        [ -s "$T/theme/$f" ] || { echo "FAIL the staged theme has $f"; exit 1; }
    done
    echo "ok   the theme stages with every font it names, each drawing every character it uses"
    # The terminal GRUB loads the kernel in is the menu's ground, not black (#820): gfxterm fills
    # its window with `background_color`, over any theme box. The live grub.cfg sets it once
    # gfxterm is up; grub-ground writes it into an installed machine's menu, and only for the theme.
    ground="$(sed -n 's/^desktop-color: "\(#[0-9a-f]*\)"$/\1/p' "$SRC/theme.txt")"
    [ "$ground" = "#0e1018" ] || { echo "FAIL theme.txt's ground is #0e1018 ($ground)"; exit 1; }
    cfg="$T/live-grub.cfg"
    sed -n '/^set timeout=5$/,/^GRUBCFG$/p' "$HERE/build-debian-iso.sh" | sed '$d' > "$cfg"
    # ... and on UEFI only: inside the gfxterm block, under its own efi guard (review of a6c728c5).
    awk -v want="        background_color \"$ground\"" '
        /^if terminal_output gfxterm; then$/ { on = 1; next }
        on && /^fi$/ { exit }
        on && index($0, "    if [ \"${grub_platform}\" = \"efi\" ]; then") == 1 { efi = 1; next }
        on && efi && $0 == "    fi" { efi = 0; next }
        on && /background_color/ { if (efi && $0 == want) found = 1; else stray = 1 }
        END { exit !(found && !stray) }' "$cfg" \
        || { echo "FAIL the live menu's terminal is the ground once gfxterm is up, on UEFI only"; exit 1; }
    # A computer may hold two Yantrik installs, and the first found may be the old one: every partition is looked at, there is one
    # entry for each, and with more than one nothing starts by itself. The menu is also run for real (grub-two-installs-qemu-test.sh).
    grep -qx 'insmod regexp' "$cfg" && grep -qx 'for on_disk_p in (\*,\*); do' "$cfg" \
        || { echo "FAIL the live menu goes over every partition, (*,*)"; exit 1; }
    [ "$(grep -c '^for on_disk_p in (\*,\*); do$' "$cfg")" = 2 ] || { echo "FAIL one pass counts and one makes the entries"; exit 1; }
    if grep -q 'search .*yantrik-on-this-disk' "$cfg"; then echo "FAIL no search that stops at the first install"; exit 1; fi
    grep -q 'regexp .xx. "\$on_disk_seen"' "$cfg" && grep -qx '    set timeout=-1' "$cfg" \
        || { echo "FAIL with more than one install nothing starts by itself"; exit 1; }
    [ "$(grep -c 'menuentry "\$on_disk_name"' "$cfg")" = 1 ] && grep -q 'Start Yantrik OS from this computer (disk \$on_disk_n)' "$cfg" \
        || { echo "FAIL one entry per install, saying which disk when there are several"; exit 1; }
    [ "$(LC_ALL=C grep -c 'yantrik-on-this-disk' "$cfg")" -ge 3 ] || { echo "FAIL both places the installer writes the name are looked at"; exit 1; }
    grep -qx '            configfile "$2$3"' "$cfg" || { echo "FAIL the entry starts the disk it was given (in a menuentry $1 is its title)"; exit 1; }
    if grep -v '^[[:space:]]*#' "$cfg" | LC_ALL=C grep -nP '[^\x00-\x7F]'; then echo "FAIL every line of the live menu that is not a comment is ASCII"; exit 1; fi
    echo "ok   the live menu starts each Yantrik OS on this computer, and none by itself when there are several"
    grep -qx 'sudo install -m 0755 "$SCRIPT_DIR/grub-ground" "$ROOTFS/etc/grub.d/06_yantrik_ground"' "$HERE/build-debian-iso.sh" \
        || { echo "FAIL the image carries grub-ground as /etc/grub.d/06_yantrik_ground"; exit 1; }
    touch "$T/theme.txt"
    out="$(GRUB_THEME="$T/theme.txt" GRUB_TERMINAL_OUTPUT="gfxterm" sh "$HERE/grub-ground")"
    # The same colour in numbers, see-through and cleared once: a hidden menu left the window black.
    rgb="$(printf '%d,%d,%d,0' "0x$(echo "$ground" | cut -c2-3)" "0x$(echo "$ground" | cut -c4-5)" "0x$(echo "$ground" | cut -c6-7)")"
    printf '%s\n' "$out" | grep -A1 -x "  background_color $rgb" | grep -qx "  clear" \
        || { echo "FAIL an installed themed menu's terminal is the ground ($rgb), cleared once"; exit 1; }
    [ -z "$(GRUB_TERMINAL_OUTPUT="gfxterm serial" sh "$HERE/grub-ground")" ] \
        && [ -z "$(GRUB_THEME="$T/none.txt" GRUB_TERMINAL_OUTPUT="gfxterm" sh "$HERE/grub-ground")" ] \
        && [ -z "$(GRUB_THEME="$T/theme.txt" GRUB_TERMINAL_OUTPUT="console serial" sh "$HERE/grub-ground")" ] \
        || { echo "FAIL a menu without the theme or gfxterm is left as it was"; exit 1; }
    if command -v grub-script-check >/dev/null 2>&1; then
        printf '%s\n' "$out" > "$T/ground.cfg"
        grub-script-check "$cfg" && grub-script-check "$T/ground.cfg" \
            || { echo "FAIL GRUB parses the live menu and the installed ground"; exit 1; }
    fi
    echo "ok   the terminal GRUB loads the kernel in is the ground, not black"
    # A theme that names a font nobody made is refused, not drawn in GRUB's ASCII fallback.
    sed 's/DejaVu Sans Bold 28/DejaVu Sans Bold 99/' "$SRC/theme.txt" > "$T/theme/theme.txt"
    if check "$T/theme" 2>/dev/null; then echo "FAIL a font theme.txt names but nobody made is refused"; exit 1; fi
    echo "ok   a font theme.txt names but nobody made is refused"
    # The live menu's entries, and anything else the build puts in a grub.cfg, in ASCII: the
    # serial line and a GRUB without the theme draw them too.
    if LC_ALL=C grep -n 'menuentry ' "$HERE/build-debian-iso.sh" | LC_ALL=C grep -P '[^\x00-\x7F]'; then
        echo "FAIL every boot menu entry is ASCII"; exit 1
    fi
    echo "ok   every boot menu entry is ASCII"
    echo "stage-grub-theme selftest: all passed"
    exit 0
fi

[ $# -ge 1 ] || { echo "usage: $0 DEST [FONT-DIR] | selftest [FONT-DIR]" >&2; exit 2; }
stage "$1" "${2:-/usr/share/fonts/truetype/dejavu}"
