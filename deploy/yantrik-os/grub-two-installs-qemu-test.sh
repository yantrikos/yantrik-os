#!/bin/bash
# The live disc's boot menu, run for real over small disk images (#1989 follow-ups): none, one and two Yantrik installs in one
# computer. The menu is the one build-debian-iso.sh writes (read out of it), booted from an ISO made by grub-mkrescue under QEMU
# (BIOS), its serial line read. It needs qemu-system-x86_64, grub-mkrescue (xorriso, mtools), mke2fs and sfdisk; no root, no loop devices.
#
#   none:  no "Start Yantrik OS" entry, and the menu counts down to the installer.
#   one:   the entry has no "disk N" and starts by itself, whichever of the two places holds the name (a /boot of its own, or a folder).
#   two:   one entry for each, saying "disk 1" and "disk 2", and nothing starts by itself; Enter on the first starts that install.
#
# Not part of CI (QEMU is slow and not everywhere): run it by hand when this menu changes.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
for tool in qemu-system-x86_64 grub-mkrescue mke2fs sfdisk; do
    command -v "$tool" >/dev/null 2>&1 || { echo "skip: $tool is not installed"; exit 0; }
done
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
fails=0
ok() { echo "  ok   $1"; }
bad() { echo "  FAIL $1"; fails=$((fails + 1)); }

# An install on a disk of its own: one partition, the name written where the installer writes it, and a menu that says who it is.
disk() { # <name> <root|boot>
    local d="$T/$1.d"
    mkdir -p "$d/grub" "$d/boot/grub"
    printf 'echo MARK-%s\nsleep 1\nhalt\n' "$1" > "$d/grub/grub.cfg"
    cp "$d/grub/grub.cfg" "$d/boot/grub/grub.cfg"
    case "$2" in
        root) touch "$d/yantrik-on-this-disk" ;;
        boot) touch "$d/boot/yantrik-on-this-disk" ;;
    esac
    truncate -s 20M "$T/$1.img"
    echo 'start=2048, type=83' | sfdisk -q "$T/$1.img"
    mke2fs -q -t ext2 -E offset=1048576 -d "$d" "$T/$1.img" 16000k
}

mkdir -p "$T/iso/boot/grub"
sed -n '/^set timeout=5$/,/^GRUBCFG$/p' "$HERE/build-debian-iso.sh" | sed '$d' > "$T/iso/boot/grub/grub.cfg"
grub-mkrescue -o "$T/live.iso" "$T/iso" >/dev/null 2>&1 || { echo "skip: grub-mkrescue could not make an image here"; exit 0; }

boot() { # <seconds> <keys-after-12s or ""> <disk images...> -> the serial output
    local secs="$1" keys="$2"; shift 2
    local args=()
    local letter=a
    for img in "$@"; do args+=(-drive "file=$img,format=raw,if=ide,index=$(( $(printf '%d' "'$letter") - 97 ))"); letter="$(echo "$letter" | tr 'a-y' 'b-z')"; done
    { sleep 12; if [ -n "$keys" ]; then printf '%b' "$keys"; fi; sleep "$secs"; } \
        | timeout $((secs + 20)) qemu-system-x86_64 -m 384 -nographic -no-reboot -boot d -cdrom "$T/live.iso" ${args[@]+"${args[@]}"} 2>/dev/null || true
}

disk one root
disk two boot

echo "none"
out="$(boot 4 "" 2>&1)"
case "$out" in *"Start Yantrik OS"*) bad "no install: no start entry" ;; *"Install Yantrik OS"*) ok "no install: no start entry, the installer is there" ;; *) bad "no menu was seen" ;; esac

echo "one, with its own /boot partition"
out="$(boot 12 "" "$T/one.img" 2>&1)"
case "$out" in *"disk 1"*) bad "one install says no disk number" ;; *"Start Yantrik OS from this computer"*) ok "one install: the entry, with no disk number" ;; *) bad "one install: no entry" ;; esac
case "$out" in *MARK-one*) ok "one install: it starts by itself" ;; *) bad "one install: it did not start by itself" ;; esac

echo "one, with /boot a folder"
out="$(boot 12 "" "$T/two.img" 2>&1)"
case "$out" in *MARK-two*) ok "one install (folder): it starts by itself" ;; *) bad "one install (folder): it did not start by itself" ;; esac

echo "two"
out="$(boot 8 "" "$T/one.img" "$T/two.img" 2>&1)"
case "$out" in *"(disk 1)"*"(disk 2)"*) ok "two installs: an entry for each, saying which" ;; *) bad "two installs: entries not both seen" ;; esac
case "$out" in *MARK-*) bad "two installs: something started by itself" ;; *) ok "two installs: nothing starts by itself" ;; esac
out="$(boot 10 "\r" "$T/one.img" "$T/two.img" 2>&1)"
case "$out" in *MARK-one*) ok "two installs: Enter starts the first" ;; *) bad "two installs: Enter did not start the first" ;; esac

[ "$fails" = 0 ] && echo "grub two installs: all ok" || { echo "grub two installs: $fails failed"; exit 1; }
