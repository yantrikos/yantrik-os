#!/bin/bash
# ═══════════════════════════════════════════════════════════════
# build-debian-iso.sh — Create a bootable Yantrik OS ISO (Debian-based)
# ═══════════════════════════════════════════════════════════════
#
# Builds a Debian Trixie-based live/installer ISO containing:
#   - Debian 13 (testing) minimal (glibc, systemd, NetworkManager)
#   - labwc Wayland compositor (Yantrik runs fullscreen)
#   - Yantrik UI + CLI binaries (pre-compiled)
#   - MiniLM embedder model (~87MB)
#   - Whisper tiny model (~146MB)
#   - Qwen 3.5 4B GGUF offline LLM (~2.5GB)
#   - Calamares installer for disk installation
#   - All packages baked in — NO internet needed for install
#
# Output: yantrik-os-<version>.iso
#
# Requirements (run on Ubuntu/WSL2):
#   - debootstrap, xorriso, squashfs-tools, grub-pc-bin, grub-efi-amd64-bin
#   - sudo access
#   - yantrik-ui + yantrik binaries already built (release)
#
# Usage:
#   ./build-debian-iso.sh                     # default (Ollama backend)
#   ./build-debian-iso.sh --with-llm          # include offline LLM (~2.5GB)
#   ./build-debian-iso.sh --with-models       # compatibility flag, offline voice is included
#   YANTRIK_BINARY=/path/to/bin ./build-debian-iso.sh
#
# Test:
#   qemu-system-x86_64 -m 4G -cdrom yantrik-os-*.iso -boot d \
#     -enable-kvm -display gtk -device virtio-vga
#
# VirtualBox:
#   Import ISO as boot media, 4GB RAM, EFI enabled
# ═══════════════════════════════════════════════════════════════

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

# Where cargo ACTUALLY puts things, asked of cargo rather than assumed — the same question
# build-release.sh asks, for the same reason.
#
# This used to read "${CARGO_TARGET_DIR:-/home/yantrik/target-yantrik}": one developer's home
# directory, hardcoded. On every machine but that one the prerequisite check below looked for
# yantrik-ui in a directory that does not exist and the build refused to start, with a message
# telling you to run a build you had already run.
TARGET_DIR="${TARGET_DIR:-$( \
  cd "$PROJECT_ROOT" && cargo metadata --format-version 1 --no-deps --offline 2>/dev/null \
    | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')}"
[ -n "$TARGET_DIR" ] || TARGET_DIR="${CARGO_TARGET_DIR:-$PROJECT_ROOT/target}"

# ── Configuration ──
# From git, like the tarball's. A version hardcoded in a build script names whatever it named
# the day it was written: this said 0.3.0 for five months, across every commit, so two ISOs
# built a season apart had the same filename and nothing on either could tell them apart.
#
# Exported, so build-release.sh below packages the bundle under this same string rather than
# running `git describe` again for itself. Two describes a few minutes apart can differ — a tag
# pushed between them is enough — and then the ISO's filename names one build while the BUILD
# marker inside it names another.
export YANTRIK_VERSION="${YANTRIK_VERSION:-$(git -C "$PROJECT_ROOT" describe --tags --match "v[0-9]*" --always --dirty 2>/dev/null)}"
[ -n "$YANTRIK_VERSION" ] || export YANTRIK_VERSION="0.0.0-unknown"
DEBIAN_SUITE="trixie"
DEBIAN_MIRROR="http://deb.debian.org/debian"
DEBIAN_SECURITY_MIRROR="http://deb.debian.org/debian-security"
ARCH="amd64"

WORK_DIR="/tmp/yantrik-debian-iso"
ROOTFS="$WORK_DIR/rootfs"
ISO_DIR="$WORK_DIR/iso"
OUTPUT="yantrik-os-${YANTRIK_VERSION}.iso"

# What the OS is made of is DISCOVERED by build-release.sh, never listed here.
# This script used to name two binaries and therefore shipped an ISO with no apps
# and no services — a desktop that looked right and could not open anything.
# Set RELEASE_TARBALL to reuse a prebuilt artifact instead of repackaging.
RELEASE_TARBALL="${RELEASE_TARBALL:-}"

# The mind is its own bundle, built from the yantrik-mind repository by its
# deploy/yantrik-os/package.sh, and installed BESIDE the OS (/opt/yantrik-mind), not
# inside it. Required: an image without it boots a body with no mind, which is the
# failure a fresh install exists to catch. YANTRIK_ISO_WITHOUT_MIND=1 builds one on purpose.
MIND_TARBALL="${MIND_TARBALL:-}"

INCLUDE_LLM=false
INCLUDE_WHISPER=true
# Embedder is ALWAYS included — essential for CognitiveRouter (Core Mode)
# Without it, 80% of functionality is lost. Only 22MB.

# ── Parse flags ──
for arg in "$@"; do
    case "$arg" in
        --with-llm)     INCLUDE_LLM=true; INCLUDE_WHISPER=true ;;
        --with-models)  INCLUDE_WHISPER=true ;;
        --no-embedder)  NO_EMBEDDER=true ;;
        --help|-h)
            echo "Usage: $0 [--with-models] [--with-llm]"
            echo "  (default)      Include embedder for Core Mode (~22MB, always)"
            echo "  --with-models  Offline voice is always included"
            echo "  --with-llm    Include all models + offline LLM (+2.7GB)"
            echo ""
            echo "Embedder is always included (essential for CognitiveRouter)."
            echo "Without it, tool routing, recipe matching, and most"
            echo "interactions require an external LLM."
            exit 0
            ;;
    esac
done

# ── Colors ──
CYAN='\033[0;36m'
GREEN='\033[0;32m'
AMBER='\033[0;33m'
RED='\033[0;31m'
BOLD='\033[1m'
DIM='\033[2m'
NC='\033[0m'

step()  { echo -e "\n${CYAN}::${NC} ${BOLD}$1${NC}"; }
info()  { echo -e "   ${DIM}$1${NC}"; }
ok()    { echo -e "   ${GREEN}✓${NC} $1"; }
warn()  { echo -e "   ${AMBER}!${NC} $1"; }
fail()  { echo -e "   ${RED}✗${NC} $1"; exit 1; }

echo
echo -e "${CYAN}╔═══════════════════════════════════════════════════╗${NC}"
# No "v" prefix here: git describe already returns one (v0.1.0-217-g48ac75c), and the banner
# printed "vv0.1.0-217-g48ac75c".
echo -e "${CYAN}║${NC}  ${BOLD}Yantrik OS${NC} — Debian ISO Builder ${YANTRIK_VERSION}         ${CYAN}║${NC}"
echo -e "${CYAN}║${NC}  ${DIM}Fully offline-capable installation ISO${NC}           ${CYAN}║${NC}"
echo -e "${CYAN}╚═══════════════════════════════════════════════════╝${NC}"
echo
echo -e "  Base:       ${BOLD}Debian ${DEBIAN_SUITE}${NC} (${ARCH})"
echo -e "  Core Mode:   ${BOLD}always (embedder baked in)${NC}"
echo -e "  Voice:       ${BOLD}${INCLUDE_WHISPER}${NC}"
echo -e "  Offline LLM: ${BOLD}${INCLUDE_LLM}${NC}"
echo -e "  Output:     ${BOLD}${OUTPUT}${NC}"
echo

# ── Verify prerequisites ──
MISSING=""
for cmd in debootstrap xorriso mksquashfs grub-mkrescue setcap getcap; do
    command -v "$cmd" &>/dev/null || MISSING="$MISSING $cmd"
done
if [ -n "$MISSING" ]; then
    fail "Missing tools:$MISSING\n  Install: sudo apt install debootstrap xorriso squashfs-tools grub-pc-bin grub-efi-amd64-bin mtools"
fi

if [ -n "$RELEASE_TARBALL" ]; then
    [ -f "$RELEASE_TARBALL" ] || fail "RELEASE_TARBALL not found: $RELEASE_TARBALL"
elif [ ! -x "$TARGET_DIR/release/yantrik-ui" ]; then
    fail "No built workspace at $TARGET_DIR/release\n  Build first: cargo build --release --workspace"
fi

# ── Cleanup function ──
cleanup() {
    echo "Cleaning up mounts..."
    for mp in proc sys dev/pts dev; do
        sudo umount "$ROOTFS/$mp" 2>/dev/null || true
    done
}
trap cleanup EXIT

# ═══════════════════════════════════════════════════════════════
# STEP 1: Bootstrap Debian rootfs
# ═══════════════════════════════════════════════════════════════
step "[1/10] Bootstrapping Debian ${DEBIAN_SUITE} rootfs..."

sudo rm -rf "$WORK_DIR"
mkdir -p "$ROOTFS" "$ISO_DIR/boot/grub" "$ISO_DIR/live" "$ISO_DIR/install"
# The image's own "/" is root's. Made by whoever runs this script, it went into the image as the
# build account's (1001 on the CI runner); the live system's overlay hid that, and an unpacked
# image would not (25 Dec 2026).
sudo chown root:root "$ROOTFS"

sudo debootstrap \
    --arch="$ARCH" \
    --variant=minbase \
    --include=systemd,systemd-sysv,dbus,udev,sudo,ca-certificates,locales,wget,curl \
    "$DEBIAN_SUITE" "$ROOTFS" "$DEBIAN_MIRROR"

ok "Base system bootstrapped"

# Mount for chroot
sudo mount -t proc proc "$ROOTFS/proc"
sudo mount -t sysfs sysfs "$ROOTFS/sys"
sudo mount --bind /dev "$ROOTFS/dev"
sudo mount --bind /dev/pts "$ROOTFS/dev/pts"
sudo cp /etc/resolv.conf "$ROOTFS/etc/resolv.conf"

# ═══════════════════════════════════════════════════════════════
# STEP 2: Configure apt sources + install packages
# ═══════════════════════════════════════════════════════════════
step "[2/10] Installing system packages (all cached for offline)..."

# Sources in the deb822 form Debian 13 uses, with contrib + non-free for firmware, and the
# security and updates suites (#1681): without them an installed machine never gets a Debian
# security fix. yantrik-update reconcile adds the same two suites to a machine installed before.
sudo mkdir -p "$ROOTFS/etc/apt/sources.list.d"
sudo rm -f "$ROOTFS/etc/apt/sources.list"
sudo tee "$ROOTFS/etc/apt/sources.list.d/debian.sources" > /dev/null <<APT
Types: deb
URIs: ${DEBIAN_MIRROR}
Suites: ${DEBIAN_SUITE} ${DEBIAN_SUITE}-updates
Components: main contrib non-free non-free-firmware
Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg

Types: deb
URIs: ${DEBIAN_SECURITY_MIRROR}
Suites: ${DEBIAN_SUITE}-security
Components: main contrib non-free non-free-firmware
Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg
APT

# Security fixes arrive on their own: unattended-upgrades (in packages.list) limited to the
# security origin, never rebooting and never removing anything. The reboot a kernel or libc fix
# needs is told to the person (/var/run/reboot-required; yantrik-update status says it).
sudo mkdir -p "$ROOTFS/etc/apt/apt.conf.d"
sudo tee "$ROOTFS/etc/apt/apt.conf.d/20auto-upgrades" > /dev/null <<'APT'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
APT
# The two #clear lines empty Debian's own lists (50unattended-upgrades names the main archive too)
# before ours is added, so only the security suite is left. Same text as yantrik-update writes.
sudo tee "$ROOTFS/etc/apt/apt.conf.d/52yantrik-unattended-upgrades" > /dev/null <<'APT'
#clear Unattended-Upgrade::Origins-Pattern;
#clear Unattended-Upgrade::Allowed-Origins;
Unattended-Upgrade::Origins-Pattern {
    "origin=Debian,codename=${distro_codename}-security,label=Debian-Security";
};
Unattended-Upgrade::Automatic-Reboot "false";
Unattended-Upgrade::Remove-Unused-Kernel-Packages "false";
Unattended-Upgrade::Remove-New-Unused-Dependencies "false";
Unattended-Upgrade::Remove-Unused-Dependencies "false";
APT

# apt refreshes the security-update count that `yantrik-update status` reads: root runs this hook
# after `apt-get update` and every dpkg run, and it never fails apt. The helper runs the updater
# only when the updater and its directory are root's alone. Same texts as yantrik-update writes.
sudo mkdir -p "$ROOTFS/usr/lib/yantrik"
sudo tee "$ROOTFS/usr/lib/yantrik/security-cache-hook" > /dev/null <<'SH'
#!/bin/sh
# yantrik-update's security-count hook (#1681). Run by apt as root; never fails apt.
dir="${1:-/opt/yantrik/bin}"; uid="${2:-0}"
safe() {
  [ -e "$1" ] && [ ! -L "$1" ] || return 1
  [ "$(stat -c %u "$1" 2>/dev/null)" = "$uid" ] || return 1
  case "$(stat -c %A "$1" 2>/dev/null)" in ?????-??-?) return 0 ;; esac
  return 1
}
safe "$(dirname "$dir")" && safe "$dir" && safe "$dir/yantrik-update" || exit 0
timeout 120 "$dir/yantrik-update" refresh-security-cache >/dev/null 2>&1 || true
exit 0
SH
sudo chmod 0755 "$ROOTFS/usr/lib/yantrik/security-cache-hook"
sudo chown root:root "$ROOTFS/usr/lib/yantrik/security-cache-hook"
sudo tee "$ROOTFS/etc/apt/apt.conf.d/53yantrik-security-cache" > /dev/null <<'APT'
// Keeps the security-update count that `yantrik-update status` shows (#1681). Never fails apt.
APT::Update::Post-Invoke-Success { "[ -x /usr/lib/yantrik/security-cache-hook ] && /usr/lib/yantrik/security-cache-hook || true"; };
DPkg::Post-Invoke { "[ -x /usr/lib/yantrik/security-cache-hook ] && /usr/lib/yantrik/security-cache-hook || true"; };
APT

# The packages every Yantrik machine has (#854): one list, read here and by yantrik-update. The
# updater's own parser reads it, so a line one of them would refuse is refused by both, and the
# build stops rather than ship an image the updater disagrees with.
"$SCRIPT_DIR/yantrik-update" package-list "$SCRIPT_DIR/packages.list" > "$WORK_DIR/packages" \
    || fail "deploy/yantrik-os/packages.list was refused (the line is named above)"
sudo install -m 0644 -o root -g root "$WORK_DIR/packages" "$ROOTFS/tmp/yantrik-packages"

sudo chroot "$ROOTFS" /bin/bash <<'CHROOT_PACKAGES'
set -e
export DEBIAN_FRONTEND=noninteractive

apt-get update -qq

# ── Kernel + boot ──
apt-get install -y -qq \
    linux-image-amd64 \
    grub-pc grub-efi-amd64-bin \
    initramfs-tools \
    live-boot live-config live-config-systemd

# ── Wayland desktop (installer-only minimal) ──
apt-get install -y -qq \
    labwc foot \
    wl-clipboard \
    wlrctl wlr-randr \
    mesa-utils libgl1-mesa-dri libegl-mesa0 \
    libinput-tools \
    fonts-dejavu-core \
    xwayland || true

# ── Network + hardware ──
# iproute2 and iputils-ping: a machine that cannot run `ip addr` or `ping` cannot be debugged by
# the person sitting at it, and the mind's network tools were found reporting a missing `ping`
# as an unreachable internet. The tools no longer need either; the person still does.
apt-get install -y -qq \
    network-manager \
    wpasupplicant \
    iproute2 iputils-ping \
    pciutils usbutils || true

# ── Clock: minbase has no time daemon; the package's default servers (Debian pool), none of ours ──
apt-get install -y -qq systemd-timesyncd
systemctl enable systemd-timesyncd.service

# ── Firmware (non-free, for real hardware) ──
# firmware-misc-nonfree also carries tigon/tg357766.bin, the firmware of the Mac mini 2012's
# Broadcom BCM57766 Ethernet, which is how that Mac first gets online.
# firmware-brcm80211: the Broadcom chips the free brcmfmac drives (BCM43602 and BCM4350 in the
# Macs of 2015 on, and many PC cards). Redistributable, unlike the BCM4331's, which
# yantrik-broadcom-wifi fetches on the machine instead (stage-mac-support.sh below).
for pkg in firmware-linux-free firmware-misc-nonfree firmware-realtek \
           firmware-iwlwifi firmware-amd-graphics firmware-brcm80211; do
    apt-get install -y -qq "$pkg" 2>/dev/null || true
done

# ── Intel Macs: fan control ──
# mbpfan drives the fans through applesmc from coretemp's readings; without it nothing on Linux
# asks the SMC for more air. stage-mac-support.sh makes it run only on Apple hardware. No
# `|| true`: a Mac whose fan is never raised is the failure this is here to prevent.
apt-get install -y -qq mbpfan

# ── VirtualBox guest support ──
apt-get install -y -qq virtualbox-guest-utils 2>/dev/null || true

# ── Yantrik UI runtime dependencies ──
apt-get install -y -qq \
    speech-dispatcher libspeechd2 \
    2>/dev/null || true

# ── The desktop's own runtime, the shell's programs, the person's tools, the developer's ──
# Every name in packages.list (deploy/yantrik-os/packages.list, which says what each is for),
# validated on the host by the same parser yantrik-update reads it with, and handed to apt here
# as separate arguments. That list is also what yantrik-update installs on a machine that lacks
# any of it (#854), so a package added there reaches new images and updated machines alike.
# No `|| true`: a desktop missing its runtime is a failed build, and the parity check after this
# step names anything user-data.yaml gains later.
mapfile -t YANTRIK_PACKAGES < /tmp/yantrik-packages
[ "${#YANTRIK_PACKAGES[@]}" -gt 0 ] || { echo "the package list reached the chroot empty"; exit 1; }
# Exact names only: apt-get reads a name with `.` or `+` that no package has exactly as a regex,
# and would install whatever matched. yantrik-update makes the same check (apt_known_names).
apt-cache pkgnames > /tmp/yantrik-known-packages
for pkg in "${YANTRIK_PACKAGES[@]}"; do
    grep -qxF -- "$pkg" /tmp/yantrik-known-packages \
        || { echo "packages.list names $pkg, and the mirror has no package of exactly that name"; exit 1; }
done
rm -f /tmp/yantrik-known-packages
apt-get install -y -qq "${YANTRIK_PACKAGES[@]}"
rm -f /tmp/yantrik-packages

# Nothing talks to podman's API: the app runs the CLI. So no socket for it is left listening, for
# root or for anyone, whatever the package's defaults are.
systemctl disable podman.socket 2>/dev/null || true
systemctl --global disable podman.socket 2>/dev/null || true

# ── Utilities (installer essentials) ──
apt-get install -y -qq \
    jq parted rsync squashfs-tools openssh-server openssl \
    dosfstools e2fsprogs grub-efi-amd64-bin grub-pc-bin \
    efibootmgr \
    libpam-modules initramfs-tools || true

# ── Disk encryption (#400 step b) ──
# The installer encrypts the root by default: cryptsetup makes and opens it, cryptsetup-initramfs
# puts the unlock into the installed initramfs, and console-setup the keymap beside it, so a
# passphrase typed on a German keyboard is read as German. Copied onto the disk with the rest of
# the live system. No `|| true`: without them an encrypted install cannot boot.
apt-get install -y -qq     cryptsetup     cryptsetup-initramfs     console-setup

# The pre-boot screen the disk's password is typed on (stage-boot-unlock.sh): plymouth draws it
# on whatever framebuffer the firmware left (simpledrm/efifb on a Mac mini, no GPU driver),
# plymouth-label and DejaVu write its words, busybox runs the keyscript in the initramfs. Without
# any of them the keyscript asks in text, with the same words; so `|| true` is not needed to
# boot, but they are expected, and the stage below checks.
apt-get install -y -qq     plymouth     plymouth-label     fonts-dejavu-core     busybox

# ── Calamares installer ──
apt-get install -y -qq \
    2>/dev/null || {
        echo "Calamares not in repos — will use text installer"
    }

# ── Locale ──
echo "en_US.UTF-8 UTF-8" > /etc/locale.gen
locale-gen
update-locale LANG=en_US.UTF-8

# ── Regenerate initramfs with live-boot hooks ──
# CRITICAL: live-boot was installed after the kernel, so the initrd
# doesn't contain the live-boot hooks yet. Without this, the ISO
# will kernel panic (can't find root) and reboot loop.
update-initramfs -u

# ── Clean apt cache but keep .deb files for offline install ──
# We keep /var/cache/apt/archives/ populated so the installed system
# can reinstall packages without internet
apt-get clean

echo "Package installation complete"
CHROOT_PACKAGES

ok "All packages installed"

# The ISO and a cloud-init machine run the same shell, so they need the same packages. The two
# lists drifted — chromium, the notification daemon, the portals and a dozen more were only in
# user-data.yaml — and nothing noticed until a person clicked Browser on an installed machine.
# Every package cloud-init installs must be installed here.
CLOUD_INIT_PACKAGES=$(awk '
    /^packages:/ { inlist = 1; next }
    inlist && /^[^ #]/ { inlist = 0 }
    inlist && /^  - / { sub(/^  - /, ""); sub(/[ 	]*#.*/, ""); print }
' "$SCRIPT_DIR/cloud-init/user-data.yaml")
[ -n "$CLOUD_INIT_PACKAGES" ] || fail "read no packages from cloud-init/user-data.yaml"
MISSING_PACKAGES=""
for pkg in $CLOUD_INIT_PACKAGES; do
    status=$(sudo chroot "$ROOTFS" dpkg-query -W -f='${db:Status-Status}' "$pkg" 2>/dev/null || true)
    [ "$status" = "installed" ] || MISSING_PACKAGES="$MISSING_PACKAGES $pkg"
done
[ -z "$MISSING_PACKAGES" ]     || fail "installed by cloud-init but not in the ISO:$MISSING_PACKAGES"
ok "Every package cloud-init installs is in the image ($(echo $CLOUD_INIT_PACKAGES | wc -w))"

# ── mise, for language runtimes (#401) ──
# `mise use node@lts` and the like: node, python, go, rust and the rest, per project, into the
# person's own home. Debian 13 does not package mise, so this is upstream's release binary, pinned
# and checked against the sha256 its release publishes (SHASUMS256.txt, and GitHub's own digest
# of the asset) before it goes anywhere near the image. Pinned because an image must say what it
# contains; moving it is a deliberate edit of both lines. Root's, in /usr/local/bin, so neither a
# mind nor `mise self-update` running as the person can replace it. Image only: at 135 MB it
# does not ride in the update bundle, and the updater fetches nothing from a URL like this one.
MISE_VERSION="v2026.9.12"
MISE_SHA256="e79ae57945034903aee8aa2ea66b4c7ca9cd4f4edd5a8a78a589cbae6d0f428a"
MISE_ASSET="mise-${MISE_VERSION}-linux-x64"
MISE_URL="https://github.com/jdx/mise/releases/download/${MISE_VERSION}/${MISE_ASSET}"
# A copy in cache/ (see build-llama-variants.sh for the same arrangement) saves the download; it is
# checked exactly as a fresh one is.
MISE_BIN="$SCRIPT_DIR/cache/$MISE_ASSET"
if [ ! -f "$MISE_BIN" ]; then
    info "mise ${MISE_VERSION} (~135MB)..."
    MISE_BIN="$WORK_DIR/$MISE_ASSET"
    wget -q -O "$MISE_BIN" "$MISE_URL" || fail "could not download $MISE_URL"
fi
[ "$(sha256sum "$MISE_BIN" | cut -d' ' -f1)" = "$MISE_SHA256" ] \
    || fail "$MISE_BIN does not match the pinned sha256 for mise ${MISE_VERSION}; not putting it in the image"
sudo install -m 0755 -o root -g root "$MISE_BIN" "$ROOTFS/usr/local/bin/mise"
# Captured, then matched: `mise --version | grep -q` under pipefail fails whenever grep stops
# reading first.
MISE_SAYS="$(sudo chroot "$ROOTFS" env HOME=/root /usr/local/bin/mise --version 2>/dev/null || true)"
case "$MISE_SAYS" in
    *"${MISE_VERSION#v}"*) ;;
    *) fail "mise ${MISE_VERSION} does not run inside the image (it said: ${MISE_SAYS:-nothing})" ;;
esac
ok "mise ${MISE_VERSION} (sha256 checked) in /usr/local/bin"

# ── The one-password start (an encrypted install asks once, before boot) ──
# The keyscript, the initramfs hook and marker, the session's root helper and the plymouth theme.
# Nothing in them acts unless an install names the keyscript in crypttab, so the live system
# and an unencrypted install are unchanged.
sudo sh "$SCRIPT_DIR/stage-boot-unlock.sh" "$ROOTFS" \
    || fail "stage-boot-unlock.sh failed — an encrypted install would ask for its password in plain text"
sudo chroot "$ROOTFS" plymouth-set-default-theme yantrik \
    || warn "plymouth-set-default-theme could not select the Yantrik theme; writing plymouthd.conf by hand"
# The theme as the initramfs hooks read it (plymouthd.conf's Theme=, initramfs-hook's
# default_is_yantrik), checked rather than assumed: without it the splash stays out of the initrd.
if ! sudo grep -qsx 'Theme=yantrik' "$ROOTFS/etc/plymouth/plymouthd.conf"; then
    sudo mkdir -p "$ROOTFS/etc/plymouth"
    printf '[Daemon]\nTheme=yantrik\nShowDelay=0\n' | sudo tee "$ROOTFS/etc/plymouth/plymouthd.conf" >/dev/null
fi
# Again, now that the theme is chosen: the live initrd (and an unencrypted install's, copied from
# it) carries plymouth with the theme it was built with, and the one built above predates it. This
# is what draws the boot splash on the ISO's Install and Try entries and an unencrypted install.
# Every kernel's, so whichever initrd is copied into live/ below is a rebuilt one.
sudo chroot "$ROOTFS" update-initramfs -u -k all 2>&1 | tee "$WORK_DIR/update-initramfs-splash.log" \
    || fail "update-initramfs failed after choosing the plymouth theme — the live initrd would be stale"
# The socket's group. Empty in the image; enrol makes the installed account its one member.
sudo chroot "$ROOTFS" groupadd -f --system yantrik-boot-unlock \
    || fail "could not make group yantrik-boot-unlock — the boot-unlock socket would not start"
for required in usr/lib/yantrik/boot-unlock/askpass usr/lib/yantrik/boot-unlock/consume \
                etc/initramfs-tools/hooks/yantrik-unlock etc/initramfs-tools/scripts/local-bottom/yantrik-unlock \
                etc/initramfs-tools/scripts/init-top/00-yantrik-quiet-keys etc/initramfs-tools/scripts/panic/yantrik-quiet-keys \
                usr/share/plymouth/themes/yantrik/yantrik.script usr/share/plymouth/themes/yantrik/emblem.png \
                usr/sbin/plymouthd usr/lib/yantrik/boot-unlock/splash \
                etc/systemd/system/yantrik-splash-release.service \
                etc/systemd/system/yantrik-splash-handoff.service \
                etc/systemd/system/plymouth-quit.service.d/yantrik-splash.conf \
                etc/systemd/system/plymouth-quit-wait.service.d/yantrik-splash.conf \
                etc/systemd/system/sockets.target.wants/yantrik-boot-unlock.socket \
                etc/systemd/system/multi-user.target.wants/yantrik-boot-unlock-expire.service \
                usr/bin/jq usr/sbin/cryptsetup; do
    # Inside the image: the .wants links are absolute, and would be read against the build host.
    sudo chroot "$ROOTFS" test -e "/$required" || fail "$required missing from the image — the one-password start would not work"
done
sudo chroot "$ROOTFS" getent group yantrik-boot-unlock >/dev/null \
    || fail "group yantrik-boot-unlock missing from the image — the boot-unlock socket would not start"
# The splash in the live initrd itself, read back rather than assumed: without it the Install and
# Try entries boot black, as they did before there was one. Read with the image's own lsinitramfs,
# in the chroot: the build host need not have initramfs-tools (the CI runner does not), and there
# a missing or older lsinitramfs reads as "no splash". Fatal, so a black live boot cannot ship; the
# lines above it say which theme the hooks saw and what they said. The same initrd the ISO copies.
INITRD_NOW=$(ls "$ROOTFS/boot/initrd.img-"* 2>/dev/null | head -1)
[ -n "$INITRD_NOW" ] || fail "no initrd in $ROOTFS/boot after update-initramfs"
if sudo chroot "$ROOTFS" lsinitramfs "/boot/${INITRD_NOW##*/}" > "$WORK_DIR/live-initrd.list" 2>&1 \
    && grep -q "usr/share/plymouth/themes/yantrik/emblem.png$" "$WORK_DIR/live-initrd.list"; then
    ok "Boot splash (the Yantrik emblem) is in the live initrd (${INITRD_NOW##*/})"
else
    # What to look at, before failing: which theme the hooks saw, and what they said.
    sudo cat "$ROOTFS/etc/plymouth/plymouthd.conf" 2>/dev/null | sed 's/^/  plymouthd.conf: /' || true
    grep -E "yantrik|plymouth|^W:|^E:" "$WORK_DIR/update-initramfs-splash.log" | sed 's/^/  update-initramfs: /' || true
    grep -E "plymouth" "$WORK_DIR/live-initrd.list" | head -20 | sed 's/^/  initrd: /' || true
    fail "the live initrd (${INITRD_NOW##*/}) has no Yantrik splash (usr/share/plymouth/themes/yantrik/emblem.png) — the ISO would boot black until the shell draws"
fi
ok "Pre-boot unlock screen, boot splash, keyscript and signed-in marker staged"

# ── The boot menu's theme ──
# Made here once, from the image's own DejaVu Sans: the live image's menu is copied from it below,
# and the installer copies it to the installed machine's /boot/grub/themes/yantrik. Without it
# GRUB draws with its built-in ASCII font, and every box line and dash was a missing glyph.
sudo sh "$SCRIPT_DIR/stage-grub-theme.sh" "$ROOTFS/usr/share/yantrik/grub-theme" \
        "$ROOTFS/usr/share/fonts/truetype/dejavu" \
    || fail "stage-grub-theme.sh failed — the boot menu would be drawn in missing-glyph boxes"
ok "Boot menu theme staged, with fonts that draw it"

# ── The installed boot menu's entries say nothing on the way ──
# Debian builds GRUB with quiet_boot="0" written into /etc/grub.d/10_linux, and no
# /etc/default/grub key turns it off, so the installed menu's every entry echoed "Loading Linux
# 6.12… ..." and "Loading initial ramdisk ...": a black box of text under the theme before every
# start (14 Oct 2026). Quiet, the plain entry says nothing; the Advanced options entries, recovery
# mode among them, keep their lines (10_linux: quiet_boot = 0 || type != simple). Both installers
# run the same expression again before update-grub (installer_boot.rs, QUIET_BOOT_SED).
sudo sed -i 's/^quiet_boot="0"$/quiet_boot="1"/' "$ROOTFS/etc/grub.d/10_linux"
sudo grep -qx 'quiet_boot="1"' "$ROOTFS/etc/grub.d/10_linux" \
    || fail "10_linux has no quiet_boot switch — the installed boot menu would show GRUB's loading lines"
ok "Installed boot menu's plain entry quiet"

# ── Chromium's own calls home are off by policy (#1175, gate 9 bar 3) ──
# The companion's Chromium also takes --disable-features on its command line; this file covers
# every other start (Debian's chromium reads /etc/chromium/policies/managed/).
# /opt/yantrik is made later (the user chroot); the marker needs its folder now (root's, 0755). The chown -R of /opt/yantrik to 1000 below hands
# update-state to the user; migrate-ownership gives it back to root at install.
sudo install -d -m 0755 -o root -g root "$ROOTFS/opt/yantrik"
sudo sh "$SCRIPT_DIR/stage-chromium-policy.sh" "$ROOTFS" "$SCRIPT_DIR/chromium-managed-policy.json" opt/yantrik/update-state/chromium-policy \
        --flags "$SCRIPT_DIR/chromium-flags.conf" \
    || fail "stage-chromium-policy.sh failed — Chromium would call home on its own"
ok "Installed Chromium's no-phone-home policy"

# ── The browser opens as ours: no distribution bookmarks or first-run defaults (#1504) ──
# Debian's chromium can carry its own first-run files (master_preferences / initial_preferences,
# initial_bookmarks.html) that put the distribution's links in the bookmarks bar. We ship none of
# them; the policy above says the same on every start. disable-chromium-firstrun.sh takes them away
# (conffiles under /etc are removed, which dpkg respects; files under /usr are diverted so an upgrade
# writes them to the diverted name). The dark UI flag went in with the policy above, from the same step.
sudo sh "$SCRIPT_DIR/disable-chromium-firstrun.sh" "$ROOTFS" \
    || fail "could not take Chromium's distribution first-run files away"
ok "No distribution bookmarks or first-run preferences in Chromium"

# ── The installed boot menu's terminal is its ground, not black ──
# Between Enter and the kernel GRUB shows its terminal window, which gfxterm fills black unless
# told otherwise: a black rectangle over the menu for about 3 s (#820, the OVMF film). update-grub
# on the installed machine writes this after 00_header (grub-ground says how).
sudo install -m 0755 "$SCRIPT_DIR/grub-ground" "$ROOTFS/etc/grub.d/06_yantrik_ground"
ok "Installed boot menu's terminal in the ground"

# ── The live system's shutdown says nothing about removing its medium ──
# live-tools' system-shutdown hook ejected the disk the medium is on and waited for ENTER after
# "Please remove the live-medium". On a Mac the installer is a partition of the internal disk
# (YKINSTALL). Ours opens a disc's tray and otherwise does nothing (yantrik-live-medium-eject).
#
# Diverted under both names. With merged /usr they are one file, but dpkg matches a diversion by
# the path a package lists: live-tools ships /bin/live-medium-eject today, and a live-tools that
# moved it to /usr/bin would, with only the /bin diversion, write its own over ours through the
# /bin symlink. The first --rename moves the package's file aside; the second finds nothing left
# to move and only records the name.
for name in /bin/live-medium-eject /usr/bin/live-medium-eject; do
    sudo chroot "$ROOTFS" dpkg-divert --local --rename --divert "$name.live-tools" --add "$name" >/dev/null \
        || fail "could not set live-tools' $name aside"
done
sudo install -m 0755 -o root -g root "$SCRIPT_DIR/yantrik-live-medium-eject" "$ROOTFS/bin/live-medium-eject" \
    || fail "could not install yantrik-live-medium-eject"
# Without merged /usr the two names are two files, and both are ours.
[ "$ROOTFS/bin/live-medium-eject" -ef "$ROOTFS/usr/bin/live-medium-eject" ] \
    || sudo install -m 0755 -o root -g root "$SCRIPT_DIR/yantrik-live-medium-eject" "$ROOTFS/usr/bin/live-medium-eject" \
    || fail "could not install yantrik-live-medium-eject as /usr/bin/live-medium-eject"
# dpkg-divert --truename is where dpkg writes a package's copy of a name: for both names it must
# be the .live-tools path, never a path holding our script; and what the shutdown hook runs,
# /bin/live-medium-eject (and /usr/bin/live-medium-eject), must be our script.
for name in /bin/live-medium-eject /usr/bin/live-medium-eject; do
    truename="$(sudo chroot "$ROOTFS" dpkg-divert --truename "$name")"
    [ "$truename" = "$name.live-tools" ] \
        || fail "dpkg would write live-tools' $name to $truename, over ours"
    sudo cmp -s "$SCRIPT_DIR/yantrik-live-medium-eject" "$ROOTFS$name" \
        || fail "$name is not yantrik-live-medium-eject"
done
ok "The live system's shutdown leaves an internal installer partition alone"

# ── Intel Macs (the Mac mini 2012 is the first real machine this image runs on) ──
# Fan control, and the Broadcom BCM4331 Wi-Fi driver fetched from Debian on the machine once it
# is online: neither the wl module nor Broadcom's b43 firmware may be redistributed in a public
# image, so neither is in it. See yantrik-broadcom-wifi for the whole reasoning.
sudo sh "$SCRIPT_DIR/stage-mac-support.sh" "$ROOTFS" \
    || fail "stage-mac-support.sh failed — the image would not drive a Mac's fans or Wi-Fi"
sudo chroot "$ROOTFS" systemctl enable mbpfan.service \
    || fail "could not enable mbpfan.service"
for required in usr/lib/yantrik/yantrik-broadcom-wifi usr/lib/yantrik/yantrik-mac-fans \
                etc/systemd/system/multi-user.target.wants/yantrik-broadcom-wifi.service \
                etc/systemd/system/yantrik-broadcom-wifi-recover.service \
                etc/systemd/system/timers.target.wants/yantrik-broadcom-wifi-recover.timer \
                etc/systemd/system/mbpfan.service.d/yantrik-apple.conf \
                etc/NetworkManager/dispatcher.d/90-yantrik-broadcom-wifi; do
    # Inside the chroot: a unit's enable link is absolute, and from the host it would resolve
    # against the build machine's /etc, not the image's.
    sudo chroot "$ROOTFS" test -e "/$required" || fail "$required missing from the image"
done
sudo chroot "$ROOTFS" bash -n /usr/lib/yantrik/yantrik-broadcom-wifi \
    || fail "yantrik-broadcom-wifi does not parse"
# Neither of these may ever be in a published image (see above).
if sudo chroot "$ROOTFS" dpkg-query -W -f='${db:Status-Status}\n' broadcom-sta-dkms firmware-b43-installer 2>/dev/null \
        | grep -qx installed; then
    fail "broadcom-sta-dkms or firmware-b43-installer is installed in the image — it cannot be published"
fi
ok "Intel Mac support: mbpfan (Apple hardware only), BCM4331 Wi-Fi fetched on first network, wl reloaded if it wedges"

# ═══════════════════════════════════════════════════════════════
# STEP 3: Create yantrik user + directory structure
# ═══════════════════════════════════════════════════════════════
step "[3/10] Creating user and directories..."

sudo chroot "$ROOTFS" /bin/bash <<'CHROOT_USER'
set -e

# The shell's defaults for every account made from this skeleton (#401): completion, a git-aware
# prompt, mise. One line of ours at the end of Debian's own ~/.bashrc, sourcing a file that ships
# with each update, so the defaults can move on without anyone's ~/.bashrc being rewritten, and
# anything a person adds below the line wins. The file lands in step 4.
if ! grep -q '/opt/yantrik/share/shell/bashrc' /etc/skel/.bashrc; then
    cat >> /etc/skel/.bashrc <<'SKEL'

# Yantrik OS: completion, a git-aware prompt and mise. Your own settings go below this.
if [ -r /opt/yantrik/share/shell/bashrc ]; then
    . /opt/yantrik/share/shell/bashrc
fi
SKEL
fi

# Subordinate ids for rootless podman (#401). useradd hands an account a range only when
# /etc/subuid already exists, and usermod refuses to add one when it does not, so both files are
# there first. The installers' useradd then gives each new account its own range from them.
for f in /etc/subuid /etc/subgid; do
    [ -e "$f" ] || install -m 0644 -o root -g root /dev/null "$f"
done

# Create yantrik user
useradd -m -s /bin/bash -G sudo,video,audio,input yantrik
# The first account on this filesystem, so 100000 is free whichever way useradd went. Checked
# after, not assumed: a podman with no range pulls almost no image.
grep -q '^yantrik:' /etc/subuid || usermod --add-subuids 100000-165535 yantrik
grep -q '^yantrik:' /etc/subgid || usermod --add-subgids 100000-165535 yantrik
grep -q '^yantrik:' /etc/subuid
grep -q '^yantrik:' /etc/subgid
echo "yantrik:yantrik" | chpasswd
# Root is locked. It used to be root:root with SSH root login allowed, and the installer copies
# this filesystem, so every installed machine accepted that login from the network.
passwd -l root

# Passwordless sudo for yantrik — on the LIVE image only: the installer runs from this session and
# needs root without a terminal. An installed machine does not keep it: the installer's
# `yantrik-update migrate-ownership` puts the narrow rule in place and removes this file (#397).
echo "yantrik ALL=(ALL) NOPASSWD: ALL" > /etc/sudoers.d/yantrik
chmod 440 /etc/sudoers.d/yantrik

# Directory structure
mkdir -p /opt/yantrik/{bin,data,logs,models/{embedder,whisper,llm,tts},skills,i18n}

# Hostname
echo "yantrik" > /etc/hostname
cat > /etc/hosts <<HOSTS
127.0.0.1   localhost
127.0.1.1   yantrik
HOSTS
CHROOT_USER

ok "User yantrik created"

# ═══════════════════════════════════════════════════════════════
# STEP 4: Install Yantrik binaries
# ═══════════════════════════════════════════════════════════════
step "[4/10] Installing Yantrik OS (every binary, discovered)..."

# Package the workspace unless a prebuilt artifact was handed to us. --no-build
# because this script is not the thing that decides when to compile; it installs
# what has already been built.
if [ -z "$RELEASE_TARBALL" ]; then
    # Handed the SAME directory this script checked for yantrik-ui, spelled the way
    # build-release.sh spells it (it takes the release dir itself, not its parent). Without
    # this the two scripts resolve the target directory independently and the check above can
    # pass against one build while the tarball is packed from another.
    TARGET_DIR="$TARGET_DIR/release" "$SCRIPT_DIR/build-release.sh" --no-build --out "$WORK_DIR/dist" \
        || fail "build-release.sh failed — cannot determine what the OS contains"
    RELEASE_TARBALL="$(ls -t "$WORK_DIR/dist"/yantrik-os-*.tar.zst 2>/dev/null | head -1)"
    [ -n "$RELEASE_TARBALL" ] || fail "build-release.sh produced no tarball"
fi

UNPACK="$WORK_DIR/release-unpack"
rm -rf "$UNPACK"; mkdir -p "$UNPACK"
tar --zstd -xf "$RELEASE_TARBALL" -C "$UNPACK" --strip-components=1 \
    || fail "could not unpack $RELEASE_TARBALL"

sudo mkdir -p "$ROOTFS/opt/yantrik/bin" "$ROOTFS/opt/yantrik/models"
sudo cp -a "$UNPACK/bin/." "$ROOTFS/opt/yantrik/bin/"
sudo chmod +x "$ROOTFS/opt/yantrik/bin/"*

# libcap2-bin is installed in the rootfs above so the updater can re-apply this after a swap;
# the image tested on 2026-09-23 had no setcap at all, and the grant silently did not happen.
# perception-service is the one program here that needs privilege, and only for two calls at
# startup: `fanotify_init` (CAP_SYS_ADMIN) and joining the process connector (CAP_NET_ADMIN).
# It then applies Landlock and drops every capability, irreversibly - main.rs explains the
# ordering and why each step is load-bearing. Nothing granted them: the shell starts it as the
# user, so `fanotify_init` failed and the service came up on PSI alone, and `os_perception`
# answered fourteen requests with one apology. File capabilities on the binary are the grant:
# the kernel raises them on exec whoever runs it, the service hands them back before it serves,
# and no other binary in bin/ carries any. mksquashfs keeps xattrs and yantrik-install.sh copies
# with rsync -X, so they survive into the image and onto the disk.
# Set below, after the folder has changed owner for the last time: the kernel takes a file's
# capabilities away with its owner, and set here they never reached an image (25 Dec 2026).

# The session's own furniture: compositor config, theme, fonts, desktop entries. `yantrik-session`
# installs these into the person's session at every login. The image used to leave them out and
# start labwc with a hand-written config instead, so an installed machine drew the shell inside a
# window with a title bar while every cloud-init machine did not.
[ -d "$UNPACK/share" ] || fail "release tarball carries no share/ — the session would have no compositor config"
sudo mkdir -p "$ROOTFS/opt/yantrik/share"
sudo cp -a "$UNPACK/share/." "$ROOTFS/opt/yantrik/share/"
sudo chown -R root:root "$ROOTFS/opt/yantrik/share"
# boot-key (#2065), the initramfs's program that derives the vault's key from the disk's password:
# where askpass, the initramfs hook and consume look for it, root's 0755, like askpass. A bundle without
# it leaves the image with today's start, which the hook, askpass and consume all handle.
if [ -f "$UNPACK/share/boot-unlock/boot-key" ]; then
    # (its folder is there: stage-boot-unlock.sh made it for askpass)
    sudo install -m 0755 -o root -g root "$UNPACK/share/boot-unlock/boot-key" "$ROOTFS/usr/lib/yantrik/boot-unlock/boot-key" \
        || fail "boot-key could not be installed — the one-password start would not open the vault"
    ok "boot-key is in the image beside askpass"
else
    warn "the release carries no boot-key: an encrypted install opens the vault at the lock screen, as before"
fi
# The root helpers (#397), root-owned outside /opt/yantrik: the Package Manager's yantrik-pkg is
# the only way the desktop's account runs apt without a password.
if [ -d "$UNPACK/share/root-helpers" ]; then
    sudo install -d -m 0755 -o root -g root "$ROOTFS/usr/lib/yantrik"
    for helper in "$UNPACK/share/root-helpers/"*; do
        sudo install -m 0755 -o root -g root "$helper" "$ROOTFS/usr/lib/yantrik/$(basename "$helper")"  # root-helpers:bundle-copy
    done
fi
# The sleep guard (#1609): the helper above, and its unit, wanted by sleep.target. A second lock
# for a machine whose shell cannot run when it goes to sleep.
[ -f "$UNPACK/share/systemd/yantrik-sleep-guard.service" ] || fail "release tarball carries no share/systemd/yantrik-sleep-guard.service"
sudo install -d -m 0755 -o root -g root "$ROOTFS/etc/systemd/system/sleep.target.wants"
sudo install -m 0644 -o root -g root "$UNPACK/share/systemd/yantrik-sleep-guard.service" "$ROOTFS/etc/systemd/system/yantrik-sleep-guard.service"
sudo ln -sfn /etc/systemd/system/yantrik-sleep-guard.service "$ROOTFS/etc/systemd/system/sleep.target.wants/yantrik-sleep-guard.service"
[ -x "$ROOTFS/usr/lib/yantrik/yantrik-sleep-guard" ] || fail "the image has no /usr/lib/yantrik/yantrik-sleep-guard — the second sleep guard would not run"
# Kernel settings (#414): Yama ptrace_scope 1, so nothing a mind starts can attach to the shell.
[ -d "$UNPACK/share/sysctl" ] || fail "release tarball carries no share/sysctl — the image would let any process attach to the shell"
sudo install -d -m 0755 -o root -g root "$ROOTFS/etc/sysctl.d"
for conf in "$UNPACK/share/sysctl/"*.conf; do
    sudo install -m 0644 -o root -g root "$conf" "$ROOTFS/etc/sysctl.d/$(basename "$conf")"
done
[ -f "$ROOTFS/etc/sysctl.d/60-yantrik-ptrace.conf" ] || fail "60-yantrik-ptrace.conf missing from the image's /etc/sysctl.d"
# Where podman resolves a short image name (#401): Docker Hub, so the Container Manager's Pull of
# "nginx" works as it would with docker.
[ -d "$UNPACK/share/containers" ] || fail "release tarball carries no share/containers — the Container Manager could not pull a short image name"
sudo install -d -m 0755 -o root -g root "$ROOTFS/etc/containers/registries.conf.d"
for conf in "$UNPACK/share/containers/"*.conf; do
    sudo install -m 0644 -o root -g root "$conf" "$ROOTFS/etc/containers/registries.conf.d/$(basename "$conf")"
done
# The packages this OS patches (#872), from the payload's share/debs: each checked against the
# payload's own root-files list, as the updater checks it, then installed into the image. Not
# held: its version sorts above the Debian build it was made from and below any later one, so a
# Debian security fix still replaces it (the updater's reconcile_pinned_debs says why). The
# packages it depends on are in by now, from packages.list. A payload without one keeps labwc's own.
for deb in "$UNPACK/share/debs/"*.deb; do
    [ -f "$deb" ] || continue
    rel="debs/$(basename "$deb")"
    want="$(awk -v p="$rel" '$2 == p || $2 == "*" p { print $1; exit }' "$UNPACK/bin/yantrik-root-files.sha256")"
    [ -n "$want" ] && [ "$(sha256sum "$deb" | cut -d' ' -f1)" = "$want" ] \
        || fail "$rel is not what the payload's root-files list says it shipped — not installing it into the image"
    pkg="$(dpkg-deb -f "$deb" Package)"
    [[ "$pkg" =~ ^[a-z0-9][a-z0-9+.-]{0,99}$ ]] || fail "$rel names no plain package ($pkg)"
    sudo install -m 0644 "$deb" "$ROOTFS/tmp/$(basename "$deb")"
    sudo chroot "$ROOTFS" env DEBIAN_FRONTEND=noninteractive dpkg --force-confold -i "/tmp/$(basename "$deb")" >/dev/null \
        || fail "dpkg could not install $rel into the image"
    [ "$(sudo chroot "$ROOTFS" dpkg-query -W -f='${db:Status-Status}' "$pkg")" = installed ] \
        || fail "$pkg is not fully installed in the image"
    sudo rm -f "$ROOTFS/tmp/$(basename "$deb")"
    echo "   + $(basename "$deb")"
done
[ -r "$UNPACK/share/shell/bashrc" ] || fail "release tarball carries no share/shell/bashrc — every new account's ~/.bashrc sources it"
for required in share/labwc/rc.xml share/labwc/menu.xml share/labwc/autostart bin/yantrik-session bin/yantrik-session-chrome bin/yantrik-shell \
                bin/yantrik-session-install bin/yantrik-session-reconcile share/session/yantrik-session.service \
                share/packages.list \
                share/icons/hicolor/scalable/apps/yantrik.svg; do
    [ -e "$ROOTFS/opt/yantrik/$required" ] || fail "$required missing from the image — the desktop session would not be the shipped one"
done
# What both installers run to make an installed machine's /opt/yantrik root's (#397).
for required in bin/yantrik-update bin/yantrik-update-verify bin/yantrik-lockdown; do
    [ -x "$ROOTFS/opt/yantrik/$required" ] || fail "$required missing from the image — an install could not make /opt/yantrik root's"
done

# ── The app icon, also in the system icon theme ──
#
# It already landed under /opt/yantrik/share above, which is where the Yantrik session finds
# it because yantrik-session puts that directory on XDG_DATA_DIRS. But this image also runs
# a live installer, a polkit agent and whatever else the person launches, none of which get
# that environment — and the .desktop entries this OS ships say `Icon=yantrik` everywhere.
# So the same files go into the ordinary system theme as well, where every toolkit looks
# without being told to. Two copies of one 1.7 KB file and three small PNGs, versus a
# launcher full of blank tiles in half the contexts on the machine.
sudo mkdir -p "$ROOTFS/usr/share/icons/hicolor/scalable/apps"
sudo cp "$ROOTFS/opt/yantrik/share/icons/hicolor/scalable/apps/yantrik.svg" \
        "$ROOTFS/usr/share/icons/hicolor/scalable/apps/yantrik.svg"
for px in 48 128 256; do
    src="$ROOTFS/opt/yantrik/share/icons/hicolor/${px}x${px}/apps/yantrik.png"
    if [ -f "$src" ]; then
        sudo mkdir -p "$ROOTFS/usr/share/icons/hicolor/${px}x${px}/apps"
        sudo cp "$src" "$ROOTFS/usr/share/icons/hicolor/${px}x${px}/apps/yantrik.png"
    fi
done
# Refresh the theme cache if the tool is in the chroot; harmless and skipped if not.
sudo chroot "$ROOTFS" gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true

# The build manifest travels with the image so a running machine can answer
# "which build is this?" — a question that was unanswerable on the VM all day.
# Written as `if`, not `[ ... ] && cp`: under `set -e` a false test is the last
# command in that compound and would abort the whole build silently.
if [ -f "$UNPACK/BUILD" ]; then
    sudo cp "$UNPACK/BUILD" "$ROOTFS/opt/yantrik/BUILD"
else
    warn "release tarball carries no BUILD manifest — the image will not be able to say which build it is"
fi
if [ -f "$UNPACK/config.yaml" ]; then
    sudo cp "$UNPACK/config.yaml" "$ROOTFS/opt/yantrik/config.yaml"
else
    warn "release tarball carries no config.yaml — the machine will need one before it can talk to a model"
fi
if [ -d "$UNPACK/models" ] && [ -n "$(ls -A "$UNPACK/models" 2>/dev/null)" ]; then
    sudo cp -a "$UNPACK/models/." "$ROOTFS/opt/yantrik/models/"
fi

# A desktop with no apps behind it is the failure this whole change exists to stop,
# so assert the shape of what landed rather than trusting the copy.
INSTALLED=$(ls "$ROOTFS/opt/yantrik/bin" | wc -l)
[ "$INSTALLED" -ge 20 ] || fail "only $INSTALLED binaries landed in the image — expected the full set"
for required in yantrik-ui yantrik yantrik-notes weather-service yos; do
    [ -e "$ROOTFS/opt/yantrik/bin/$required" ] \
        || fail "$required missing from the image — the ISO would boot without it"
done
# The text installer's planner for installing beside macOS (crates/yantrik-install-target). It
# comes with the workspace build like every other binary; without it yantrik-install.sh refuses
# to install beside anything, so an image that lacks it is not one to ship.
[ -x "$ROOTFS/opt/yantrik/bin/yantrik-install-target" ] \
    || fail "yantrik-install-target missing from the image — the text installer could not install beside macOS"

# Copy i18n files if they exist
if [ -d "$PROJECT_ROOT/crates/yantrik-ui/i18n" ]; then
    sudo cp -r "$PROJECT_ROOT/crates/yantrik-ui/i18n/"* "$ROOTFS/opt/yantrik/i18n/" 2>/dev/null || true
fi

# Copy skill manifests if they exist
if [ -d "$PROJECT_ROOT/skills" ]; then
    sudo cp -r "$PROJECT_ROOT/skills/"* "$ROOTFS/opt/yantrik/skills/" 2>/dev/null || true
fi

ok "Installed $INSTALLED binaries ($(sudo du -sh "$ROOTFS/opt/yantrik/bin" | cut -f1))"

# ── What this image redistributes that we did not write ──
#
# The embedder, Whisper, Piper and its voice, the fonts, and a whole Debian system. Several of
# those licences require their terms to travel with the copy, and publishing an ISO is making
# copies. Required, not best-effort: an image with no attribution file is an image that cannot
# be published, and discovering that at upload time is discovering it too late.
[ -f "$SCRIPT_DIR/THIRD-PARTY-NOTICES.md" ] \
    || fail "no THIRD-PARTY-NOTICES.md beside this script — this image redistributes other people's software and must say so"
sudo cp "$SCRIPT_DIR/THIRD-PARTY-NOTICES.md" "$ROOTFS/opt/yantrik/THIRD-PARTY-NOTICES.md"
if [ -f "$PROJECT_ROOT/LICENSE" ]; then
    sudo cp "$PROJECT_ROOT/LICENSE" "$ROOTFS/opt/yantrik/LICENSE"
    ok "Licence and third-party notices installed"
else
    warn "the repository has no LICENSE file, so the image ships none — by default that is"
    warn "all rights reserved, and nobody who downloads the ISO may redistribute it"
fi

# ── The harnesses ──
#
# Staged by the one script that decides what of harnesses/ ships, which the release bundle uses
# too (see stage-harnesses.sh for why there must be only one). Source beside the OS, NOTHING
# ENABLED: each needs an endpoint, a model and a key that only the person has, and an image that
# started one on its own would be an image that phoned a provider the first time it booted.
#
# Each harness's unit is also staged in /etc/systemd/user, where systemd itself looks. Without it
# `systemctl --user enable --now yantrik-pi` fails with "unit not found" and the Start button on
# the Harnesses page has nothing to start. Staging a unit is not enabling it — `enable` writes a
# symlink into default.target.wants and nothing here does.
sudo sh "$SCRIPT_DIR/stage-harnesses.sh" "$PROJECT_ROOT" "$ROOTFS/opt/yantrik/share/harnesses"     "$ROOTFS/etc/systemd/user"     || fail "the harnesses did not stage — Settings would not know which minds this image ships"
ok "Harnesses staged at /opt/yantrik/share/harnesses, units in /etc/systemd/user (not enabled)"

# ── YantrikDB, every mind's memory (#677) ──
#
# From the release bundle, which bakes it (bake-memory.sh, called by build-release.sh): the same
# tree an update installs, so a machine set up from this image and one set up by update have the
# same memory. /opt/yantrik/memory, root-owned and outside share/. What is in it, and why, is in
# bake-memory.sh.
[ -d "$UNPACK/memory" ] \
    || fail "release tarball carries no memory/ — every harness install would stop at \"no yantrikdb-mcp\" (build it with build-release.sh, which bakes it)"
sh "$SCRIPT_DIR/bake-memory.sh" --check "$UNPACK/memory" \
    || fail "the release tarball's memory/ is missing a file a harness install reads"
IMAGE_PY=$(sudo chroot "$ROOTFS" python3 -c 'import sys; print("%d.%d" % sys.version_info[:2])') \
    || fail "the image has no python3 to run yantrikdb-mcp on"
BUNDLE_PY=$(sed -n 's/^image-python=//p' "$UNPACK/memory/VERSIONS")
[ "$IMAGE_PY" = "$BUNDLE_PY" ] \
    || fail "the bundle's yantrikdb-mcp is for Python $BUNDLE_PY and this image has $IMAGE_PY; rebuild the bundle with YANTRIK_IMAGE_PYTHON=$IMAGE_PY"
sudo rm -rf "$ROOTFS/opt/yantrik/memory"
sudo mkdir -p "$ROOTFS/opt/yantrik/memory"
sudo cp -a "$UNPACK/memory/." "$ROOTFS/opt/yantrik/memory/"
sudo chown -R root:root "$ROOTFS/opt/yantrik/memory"
sudo chmod -R go-w "$ROOTFS/opt/yantrik/memory"
sudo chmod 755 "$ROOTFS/opt/yantrik/memory/bin/yantrikdb-mcp"
# Asserted, not hoped: each harness's Install fails on a machine without these.
sudo chroot "$ROOTFS" /usr/bin/python3 -I -c 'import sys; sys.path.insert(0, "/opt/yantrik/memory/mcp"); import yantrikdb, yantrikdb_mcp' \
    || fail "yantrikdb-mcp does not import on the image's Python"
ok "YantrikDB at /opt/yantrik/memory ($(sudo du -sh "$ROOTFS/opt/yantrik/memory" | cut -f1)), from the release bundle: $(head -n 2 "$UNPACK/memory/VERSIONS" | tr '\n' ' ')"

# ── The mind, beside the OS ──
#
# Installed and not enabled, never configured: the OS holds no model, endpoint or key for
# it. It is not started until a person chooses it (#1759); see the unit install below.
if [ "${YANTRIK_ISO_WITHOUT_MIND:-0}" = "1" ]; then
    warn "Building WITHOUT a mind (YANTRIK_ISO_WITHOUT_MIND=1) — the desktop will have only its builtin companion"
else
    [ -n "$MIND_TARBALL" ] \
        || fail "MIND_TARBALL is not set. Build one with yantrik-mind's deploy/yantrik-os/package.sh, or set YANTRIK_ISO_WITHOUT_MIND=1 to build a body without a mind on purpose"
    [ -f "$MIND_TARBALL" ] || fail "MIND_TARBALL not found: $MIND_TARBALL"
    MIND_UNPACK="$WORK_DIR/mind-unpack"
    rm -rf "$MIND_UNPACK"; mkdir -p "$MIND_UNPACK"
    tar --zstd -xf "$MIND_TARBALL" -C "$MIND_UNPACK" --strip-components=1 \
        || fail "could not unpack $MIND_TARBALL"

    # Only a mind that carries an agent token (yantrik-mind bae1353 and later) may ship. Once
    # its account is moved (yantrik-update migrate-minds), every act from it must name a live
    # token (#423's MIND rule); an older mind has none, so each of its acts is refused, on a
    # machine that looks fine until it is asked to do something. The bundle says so in its
    # manifest and its binary in a compiled-in marker: its ancestry cannot be checked from here.
    [ -f "$MIND_UNPACK/BUILD" ] \
        || fail "mind bundle carries no BUILD manifest — cannot tell which mind it is or whether it carries an agent token"
    # That, and everything else this OS relies on (command answers, #566), each declared in BUILD
    # and named in the binary's ym-capabilities marker. The list is in mind-capabilities.sh, shared
    # with `yantrik-update install-mind`.
    # shellcheck source=deploy/yantrik-os/mind-capabilities.sh
    . "$SCRIPT_DIR/mind-capabilities.sh"
    MIND_REFUSAL="$(mind_capabilities_check "$MIND_UNPACK")" \
        || fail "mind bundle $(sed -n 's/^commit=//p' "$MIND_UNPACK/BUILD"): $MIND_REFUSAL"

    sudo mkdir -p "$ROOTFS/opt/yantrik-mind/bin" "$ROOTFS/etc/systemd/user"
    sudo cp -a "$MIND_UNPACK/bin/." "$ROOTFS/opt/yantrik-mind/bin/"
    sudo chmod 755 "$ROOTFS/opt/yantrik-mind/bin/"*
    sudo cp "$MIND_UNPACK/BUILD" "$ROOTFS/opt/yantrik-mind/BUILD"
    sudo cp "$MIND_UNPACK/systemd/user/"*.service "$ROOTFS/etc/systemd/user/"
    # Owned by root: `cp -a` keeps the build user's uid, which on the installed machine is the
    # person's own uid — leaving the mind's binaries writable by every process they run.
    sudo chown -R root:root "$ROOTFS/opt/yantrik-mind"
    sudo chown root:root "$ROOTFS/etc/systemd/user/yantrik-mind.service" "$ROOTFS/etc/systemd/user/yantrik-memory.service"
    sudo chmod 644 "$ROOTFS/etc/systemd/user/yantrik-mind.service" "$ROOTFS/etc/systemd/user/yantrik-memory.service"
    # Installed, NOT enabled (#1759): the unit is present and nothing starts it. A Mind nobody
    # chose would run agent code under its own account and token and, once any model is set, spend
    # quota nobody asked for. Choosing it (Settings or the picker), or the desktop setting it up as the default (#2039), starts it, via
    # `yantrik-update harness start mind`; choosing another stops it.

    for required in yantrik-mind yantrik-memory; do
        [ -x "$ROOTFS/opt/yantrik-mind/bin/$required" ] \
            || fail "$required missing from the image — the ISO would boot without its mind"
    done
    [ -f "$ROOTFS/etc/systemd/user/yantrik-mind.service" ] \
        || fail "yantrik-mind.service is not installed in the image"
    # -L as well as -e (the links are absolute): no enable link for the Mind anywhere, user or system.
    for link in "$ROOTFS"/etc/systemd/user/*.wants/yantrik-mind.service "$ROOTFS"/etc/systemd/system/*.wants/yantrik-mind.service; do
        { [ -e "$link" ] || [ -L "$link" ]; } && fail "yantrik-mind.service is enabled in the image ($link) — it would run for a person who never chose it"
    done
    # -L as well as -e: the enable link is absolute, so from the host -e alone never sees it.
    { [ ! -e "$ROOTFS/etc/systemd/user/default.target.wants/yantrik-memory.service" ] \
        && [ ! -L "$ROOTFS/etc/systemd/user/default.target.wants/yantrik-memory.service" ]; } \
        || fail "yantrik-memory.service is enabled — it would fight the mind for the memory file"
    ok "Yantrik Mind $(sed -n 's/^commit=//p' "$ROOTFS/opt/yantrik-mind/BUILD" 2>/dev/null) installed beside the OS and not enabled (it starts when a person chooses it, or when the desktop sets it up as the default)"
fi

# ═══════════════════════════════════════════════════════════════
# STEP 5: Download AI models (baked into ISO)
# ═══════════════════════════════════════════════════════════════
step "[5/10] Downloading AI models (baked into ISO)..."

# ── MiniLM embedder (~22MB) — ALWAYS included ──
# Essential for CognitiveRouter (Core Mode). Without this, the OS
# can't route queries to tools/recipes and needs an external LLM for everything.
if [ -z "${NO_EMBEDDER:-}" ]; then
    EMB_DIR="$ROOTFS/opt/yantrik/models/embedder"
    HF_EMB="https://huggingface.co/sentence-transformers/all-MiniLM-L6-v2/resolve/main"
    info "Embedder model (~22MB) — required for Core Mode..."
    for f in config.json tokenizer.json tokenizer_config.json special_tokens_map.json model.safetensors; do
        if [ ! -f "$EMB_DIR/$f" ]; then
            sudo wget -q -O "$EMB_DIR/$f" "$HF_EMB/$f"
        fi
    done
    ok "Embedder model (CognitiveRouter enabled — 245 tools, 50 recipes)"
else
    warn "Embedder skipped (--no-embedder) — Core Mode will NOT work"
fi

# (Whisper is now always included above)

# ── Piper TTS (~66MB) — ALWAYS included for voice ──
# Natural-sounding voice synthesis via Piper (binary + voice model)
TTS_DIR="$ROOTFS/opt/yantrik/models/tts"
PIPER_URL="https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_linux_x86_64.tar.gz"
if [ ! -f "$TTS_DIR/piper" ]; then
    info "Piper TTS binary + voice model (~66MB)..."
    # Staged inside the build dir, not /tmp. `sudo wget` left a root-owned file in
    # a sticky /tmp and the unprivileged `rm` below could not remove it — under
    # `set -e` that aborted the whole ISO build at step 5 of 10, after debootstrap
    # and every apt install had already run.
    PIPER_TMP="$WORK_DIR/piper-stage"
    sudo rm -rf "$PIPER_TMP"
    sudo mkdir -p "$PIPER_TMP"
    sudo wget -q "$PIPER_URL" -O "$PIPER_TMP/piper.tar.gz"
    sudo tar xzf "$PIPER_TMP/piper.tar.gz" -C "$PIPER_TMP"
    sudo cp "$PIPER_TMP/piper/piper" "$TTS_DIR/"
    sudo cp "$PIPER_TMP/piper/lib"*.so* "$TTS_DIR/" 2>/dev/null || true
    sudo cp -r "$PIPER_TMP/piper/espeak-ng-data" "$TTS_DIR/"
    sudo chmod +x "$TTS_DIR/piper"
    sudo rm -rf "$PIPER_TMP"
    ok "Piper binary installed"
else
    ok "Piper binary (cached)"
fi
# The OS voice (pinned commit, sha256-checked, other voices removed) has its own script.
sudo bash "$SCRIPT_DIR/fetch-piper-voice.sh" "$TTS_DIR" "$WORK_DIR" || fail "Piper voice model"
ok "Piper voice model"

# Offline voice. Verify the build inputs as the builder, before copying into the image.
info "Parakeet, Whisper base and Kokoro (1,142 MB)..."
VOICE_STAGE="$(mktemp -d)"
bash "$SCRIPT_DIR/voice-assets.sh" image "$VOICE_STAGE" || fail "voice models"
sudo cp -r "$VOICE_STAGE/." "$ROOTFS/opt/yantrik/models/"
rm -rf "$VOICE_STAGE"
sudo bash "$SCRIPT_DIR/voice-runtime.sh" "$ROOTFS/opt/yantrik" "$ROOTFS/usr/lib/yantrik" || fail "voice workers"
ok "Offline voice"

# ── Offline LLM (~2.6GB) — optional, for Enhanced Mode ──
if $INCLUDE_LLM; then
    LLM_DIR="$ROOTFS/opt/yantrik/models/llm"
    LLM_GGUF="yantrik-4b.gguf"
    # A local GGUF, if the builder points at one. LOCAL_GGUF=/path/to/model.gguf.
    #
    # This used to be one developer's Windows home directory and one Ollama blob hash, written
    # into the script: on their machine the ISO silently shipped a fine-tuned model, on every
    # other machine it silently shipped a different one, and the image could not say which.
    OLLAMA_BLOB="${LOCAL_GGUF:-}"
    if [ -n "$OLLAMA_BLOB" ] && [ -f "$OLLAMA_BLOB" ]; then
        info "Copying local GGUF from $OLLAMA_BLOB ..."
        sudo cp "$OLLAMA_BLOB" "$LLM_DIR/$LLM_GGUF"
        ok "Local GGUF installed (Enhanced Mode) — sha256 $(sha256sum "$OLLAMA_BLOB" | cut -c1-16)…"
    elif [ ! -f "$LLM_DIR/$LLM_GGUF" ]; then
        info "Fine-tuned model not found, downloading base Qwen3.5-4B (~2.5GB)..."
        sudo wget -q --show-progress -O "$LLM_DIR/$LLM_GGUF" \
            "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf"
        ok "Base Qwen3.5-4B (Enhanced Mode fallback)"
    fi
else
    info "LLM skipped (use --with-llm for offline Enhanced Mode)"
fi

# ═══════════════════════════════════════════════════════════════
# STEP 6: Generate default config
# ═══════════════════════════════════════════════════════════════
step "[6/10] Generating default configuration..."

# The config a published image ships used to be a 130-line heredoc right here, which meant it
# could only be audited by reading a shell script — and that it silently overwrote the config
# the release tarball had just installed two steps ago, so the image ran on a config no other
# install path had. It is a file now: deploy/yantrik-os/config-default.yaml, greppable for the
# addresses, names and keys a public image must not carry.
#
# It still overwrites what the tarball brought, and that is deliberate: the tarball carries
# config/yantrik-ollama.yaml, the author's dev config, which names a private LAN address as the
# model endpoint and the author by name. Correct for the machine it was written for; wrong for
# every machine that boots this ISO.
[ -f "$SCRIPT_DIR/config-default.yaml" ]     || fail "no config-default.yaml beside this script — the image would ship the dev config"

# Refuse to publish somebody's private network. Cheap, and it is the check that was missing
# when the dev config was the one being shipped.
CONFIG_LEAKS=$(grep -nE '192\.168\.|10\.[0-9]+\.[0-9]+\.[0-9]+|172\.(1[6-9]|2[0-9]|3[01])\.|[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}'     "$SCRIPT_DIR/config-default.yaml" || true)
[ -z "$CONFIG_LEAKS" ]     || fail "config-default.yaml carries a private address or an e-mail address:
$CONFIG_LEAKS"

sudo cp "$SCRIPT_DIR/config-default.yaml" "$ROOTFS/opt/yantrik/config.yaml"
sudo chmod 644 "$ROOTFS/opt/yantrik/config.yaml"

# One answer to "which channel is this machine on", and one file that holds it.
#
# This used to read the channel out of config-default.yaml's `updates.channel`, which said
# `beta`. Nothing on the machine ever read that key — not the desktop, not the updater, nothing
# — but THIS line read it, so the first public nightly ISO was built to take its updates from
# beta: a channel whose newest build was six months older than the image being written. The
# config no longer carries an `updates:` section at all, so the channel is decided here, from
# this script's own default and the pipeline's override, and written to the one file that owns
# it: /opt/yantrik/update.conf.
#
# nightly, because it is the only channel that has ever had a build published to it. When
# stable starts receiving builds, change this line and the matching CHANNEL_DEFAULT in
# deploy/yantrik-os/yantrik-update — those two are the whole list.
UPDATE_CHANNEL="${YANTRIK_UPDATE_CHANNEL:-nightly}"
case "$UPDATE_CHANNEL" in
    nightly|beta|stable) ;;
    *) fail "YANTRIK_UPDATE_CHANNEL must be nightly, beta or stable (got '$UPDATE_CHANNEL')" ;;
esac
sudo tee "$ROOTFS/opt/yantrik/update.conf" > /dev/null <<UPDATECONF
# Read by yantrik-update, and by nothing else. This file is the single owner of which channel
# this machine follows, which server it follows it on, and over which scheme.
#
# Change it with: yantrik-update set-channel nightly|beta|stable
# or from the desktop: About -> UPDATES -> the channel chips.
CHANNEL=$UPDATE_CHANNEL
HOST=releases.yantrikos.com
SCHEME=https
UPDATECONF

ok "Default config installed from config-default.yaml (no model chosen, no name, no key)"
ok "Update channel: $UPDATE_CHANNEL via https://releases.yantrikos.com"

# ═══════════════════════════════════════════════════════════════
# STEP 7: Configure desktop session (labwc + auto-login)
# ═══════════════════════════════════════════════════════════════
step "[7/10] Configuring desktop session..."

# ── labwc config ──
# None in the live user's home any more (#548): the compositor's rc.xml, menu and autostart are the
# shipped ones in /etc/yantrik/labwc, and its environment is /etc/yantrik/session.env; both are
# written, root-owned, with the session unit in step 7 below.

# ── foot terminal config ──
FOOT_DIR="$ROOTFS/home/yantrik/.config/foot"
sudo mkdir -p "$FOOT_DIR"
sudo tee "$FOOT_DIR/foot.ini" > /dev/null <<'FOOTINI'
[main]
font=DejaVu Sans Mono:size=11
pad=8x4
dpi-aware=no

[scrollback]
lines=10000

[cursor]
style=beam
blink=yes

[colors]
background=0c0b10
foreground=c8c8d0
regular0=1a1a2e
regular1=e86b6b
regular2=5ac8a0
regular3=d4a04a
regular4=5ac8d4
regular5=a87bd4
regular6=5ac8d4
regular7=c8c8d0
bright0=2e2e48
bright1=f09090
bright2=7ee0c0
bright3=e0c070
bright4=80d8e8
bright5=c0a0e0
bright6=80d8e8
bright7=e0e0e8
FOOTINI

# No mako config is written.
#
# It used to be: a themed popup style for a daemon we no longer start. Leaving the file behind
# would be an instruction for a program that is not installed, and the next person to read it
# would reasonably conclude mako was meant to be running.

# Fix ownership
sudo chown -R 1000:1000 "$ROOTFS/home/yantrik"
# The LIVE image's tree is the live user's on purpose, as its blanket sudo rule above is: the live
# session runs the installer and nothing on it is kept. An installed machine must not inherit
# either (#397). The installer copies this tree and then runs `yantrik-update migrate-ownership`
# on the target, which makes /opt/yantrik root's (the person keeps logs/, data/, config.yaml),
# and puts the narrow sudo rule in place. Both installers then remove /etc/sudoers.d/yantrik,
# check the result, and lock the tree down themselves when it is not right
# (crates/yantrik-ui/src/wire/installer_ownership.rs; yantrik-lockdown for yantrik-install.sh).
# Change this line and that migration together.
sudo chown -R 1000:1000 "$ROOTFS/opt/yantrik"
sudo chown -R root:root "$ROOTFS/opt/yantrik/lib" "$ROOTFS/opt/yantrik/models"

# perception-service's two capabilities (why: where bin/ is put into the image, above).
sudo setcap cap_sys_admin,cap_net_admin=ep "$ROOTFS/opt/yantrik/bin/perception-service" \
    || fail "setcap failed on perception-service"
sudo getcap "$ROOTFS/opt/yantrik/bin/perception-service" | grep -q cap_sys_admin \
    || fail "perception-service carries no file capabilities after setcap - the image would ship it blind"

ok "labwc + foot configured"

# ── The session unit (#548) ──
# The desktop starts from a system unit and root-owned files, not tty1's autologin and a
# ~/.bash_profile: yantrik-session-install writes them (the same script the installers and
# yantrik-update run) and masks getty@tty1. `yantrik.install=true` on the kernel line is read by the
# unit, which then marks the session as the disk installer's. The live image keeps its person-owned
# /opt/yantrik tree on purpose (below), but starts the same way. The live image's pointer is drawn by
# the compositor (--vm), as in a virtual machine.
sudo mkdir -p "$ROOTFS/etc/default"
sudo sh "$SCRIPT_DIR/yantrik-session-install" --root "$ROOTFS" --user yantrik --vm \
    --src "$ROOTFS/opt/yantrik/share/session" --labwc-src "$ROOTFS/opt/yantrik/share/labwc" \
    --set WLR_RENDERER_ALLOW_SOFTWARE=1 --set WLR_RENDERER=pixman --set XDG_SESSION_TYPE=wayland \
    --set QT_QPA_PLATFORM=wayland --set MOZ_ENABLE_WAYLAND=1 --set SLINT_BACKEND=winit \
    --set LIBGL_ALWAYS_SOFTWARE=1 \
    || fail "the session unit was not put in place"
# And nothing from login itself: with ~/.hushlogin it opens the session silently (PAM_SILENT), so
# neither the motd ("ABSOLUTELY NO WARRANTY", the kernel's uname) nor the last login is printed.
# In /etc/skel too, so an account the installer makes starts with it.
sudo touch "$ROOTFS/home/yantrik/.hushlogin" "$ROOTFS/etc/skel/.hushlogin"
sudo chown 1000:1000 "$ROOTFS/home/yantrik/.hushlogin"


# Ensure XDG runtime dir exists on boot
sudo tee "$ROOTFS/etc/tmpfiles.d/yantrik-xdg.conf" > /dev/null <<'TMPFILES'
d /run/user/1000 0700 yantrik yantrik -
TMPFILES

# The Minds' workshops root (#1124): root's, with the first account's own folder (0700) in it. The
# shell never makes either; the installer makes the folder for each account it adds, and
# `yantrik-update` for every login account on a machine that was installed before.
sudo install -m 0644 "$PROJECT_ROOT/config/tmpfiles.d/yantrik-workshops.conf" "$ROOTFS/etc/tmpfiles.d/yantrik-workshops.conf"
sudo install -d -o root -g root -m 0755 "$ROOTFS/var/lib/yantrik" "$ROOTFS/var/lib/yantrik/workshops"
sudo install -d -o 1000 -g 1000 -m 0700 "$ROOTFS/var/lib/yantrik/workshops/1000"

ok "Auto-login → labwc → Yantrik configured"

# ═══════════════════════════════════════════════════════════════
# STEP 8: Configure offline LLM server (systemd)
# ═══════════════════════════════════════════════════════════════
step "[8/10] Configuring offline LLM server..."

if $INCLUDE_LLM; then
    # ── Install pre-built llama-server variants ──
    # Cache directory contains pre-built binaries:
    #   llama-server-debian-amd64       — CPU-only (always works)
    #   llama-server-debian-amd64-cuda  — NVIDIA GPU (CUDA)
    #   llama-server-debian-amd64-rocm  — AMD GPU (ROCm)
    #   llama-server-debian-amd64-vulkan — Intel Arc / generic Vulkan
    #
    # Build these with deploy/yantrik-os/cache/build-llama-variants.sh
    CACHE_DIR="$SCRIPT_DIR/cache"
    LLAMA_DIR="$ROOTFS/usr/local/lib/llama"
    sudo mkdir -p "$LLAMA_DIR"

    # CPU variant (required — always the fallback)
    CACHED_CPU="$CACHE_DIR/llama-server-debian-amd64"
    if [ -f "$CACHED_CPU" ]; then
        sudo cp "$CACHED_CPU" "$LLAMA_DIR/llama-server-cpu"
        sudo chmod +x "$LLAMA_DIR/llama-server-cpu"
        # Default symlink to CPU
        sudo ln -sf /usr/local/lib/llama/llama-server-cpu "$ROOTFS/usr/local/bin/llama-server"
        ok "llama-server CPU (pre-built cache)"
    else
        info "No cached CPU binary — building from source..."
        sudo chroot "$ROOTFS" /bin/bash <<'CHROOT_LLAMA'
set -e
export DEBIAN_FRONTEND=noninteractive
apt-get install -y -qq build-essential cmake git
cd /tmp
git clone --depth 1 https://github.com/ggerganov/llama.cpp.git 2>/dev/null || true
if [ -d llama.cpp ]; then
    cd llama.cpp
    cmake -B build -DGGML_BLAS=OFF -DGGML_CUDA=OFF \
        -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF \
        -DLLAMA_BUILD_SERVER=ON 2>/dev/null
    cmake --build build --target llama-server -j$(nproc) 2>/dev/null && {
        mkdir -p /usr/local/lib/llama
        cp build/bin/llama-server /usr/local/lib/llama/llama-server-cpu
        ln -sf /usr/local/lib/llama/llama-server-cpu /usr/local/bin/llama-server
    } || echo "llama-server build failed"
    cd /tmp && rm -rf llama.cpp
fi
# git stays: the image ships it for the person (#401), and it was installed before this ran.
apt-get remove -y -qq build-essential cmake
apt-get autoremove -y -qq
CHROOT_LLAMA
    fi

    # GPU variants (optional — installed alongside CPU)
    for variant in cuda rocm vulkan; do
        CACHED_GPU="$CACHE_DIR/llama-server-debian-amd64-${variant}"
        if [ -f "$CACHED_GPU" ]; then
            sudo cp "$CACHED_GPU" "$LLAMA_DIR/llama-server-${variant}"
            sudo chmod +x "$LLAMA_DIR/llama-server-${variant}"
            ok "llama-server ${variant} (pre-built cache)"
        fi
    done

    # ── GPU auto-detect script (runs at boot) ──
    sudo tee "$ROOTFS/usr/local/bin/llama-select-gpu" > /dev/null <<'GPUSELECT'
#!/bin/sh
# Detect GPU and symlink the best llama-server variant
LLAMA_DIR="/usr/local/lib/llama"
TARGET="/usr/local/bin/llama-server"

# Default to CPU
BEST="$LLAMA_DIR/llama-server-cpu"

if command -v lspci >/dev/null 2>&1; then
    GPU=$(lspci 2>/dev/null | grep -iE 'vga|3d|display' || true)

    if echo "$GPU" | grep -qi nvidia; then
        # Check for NVIDIA driver
        if command -v nvidia-smi >/dev/null 2>&1 && [ -f "$LLAMA_DIR/llama-server-cuda" ]; then
            BEST="$LLAMA_DIR/llama-server-cuda"
            echo "llama-select-gpu: NVIDIA GPU detected, using CUDA variant"
        fi
    elif echo "$GPU" | grep -qi 'amd\|radeon'; then
        if [ -f "$LLAMA_DIR/llama-server-rocm" ]; then
            BEST="$LLAMA_DIR/llama-server-rocm"
            echo "llama-select-gpu: AMD GPU detected, using ROCm variant"
        fi
    elif echo "$GPU" | grep -qi 'intel.*arc'; then
        if [ -f "$LLAMA_DIR/llama-server-vulkan" ]; then
            BEST="$LLAMA_DIR/llama-server-vulkan"
            echo "llama-select-gpu: Intel Arc detected, using Vulkan variant"
        fi
    fi
fi

if [ -f "$BEST" ]; then
    ln -sf "$BEST" "$TARGET"
    echo "llama-select-gpu: active → $(basename "$BEST")"
else
    echo "llama-select-gpu: no suitable variant found, keeping CPU"
fi
GPUSELECT
    sudo chmod +x "$ROOTFS/usr/local/bin/llama-select-gpu"

    # Run GPU detection before llama-server starts
    sudo mkdir -p "$ROOTFS/etc/systemd/system/llama-server.service.d"
    sudo tee "$ROOTFS/etc/systemd/system/llama-server.service.d/gpu-detect.conf" > /dev/null <<'GPUCONF'
[Service]
ExecStartPre=/usr/local/bin/llama-select-gpu
GPUCONF

    # Create systemd service for llama-server
    sudo tee "$ROOTFS/etc/systemd/system/llama-server.service" > /dev/null <<'LLAMA_SVC'
[Unit]
Description=Yantrik Offline LLM Server (Qwen 3.5 4B)
After=network.target

[Service]
Type=simple
User=yantrik
ExecStart=/usr/local/bin/llama-server \
    --model /opt/yantrik/models/llm/yantrik-4b.gguf --alias qwen3.5-4b \
    --host 127.0.0.1 --port 8341 \
    --ctx-size 4096 --threads 2 --no-mmap
Restart=on-failure
RestartSec=5

[Install]
WantedBy=multi-user.target
LLAMA_SVC

    # Enable llama-server on boot
    sudo chroot "$ROOTFS" systemctl enable llama-server 2>/dev/null || true

    ok "llama-server configured (systemd, port 8341)"

    # The model on this computer, as an AI account, the private lane and the pick — only when the
    # GGUF and the server are really in the image. The config ships naming no model (a name
    # nothing serves is a fake), so this is the one place a local model gets named, and it is
    # named for what it is: "On this computer (Qwen 3.5 4B)", served as `qwen3.5-4b` (--alias
    # above), never "yantrik-4b". LOCAL_ACCOUNT_ID is the AI accounts slug of the name
    # (ai_accounts::account::slug; a test in crates/yantrik-ui holds the two together).
    LOCAL_ACCOUNT_NAME="On this computer (Qwen 3.5 4B)"
    LOCAL_ACCOUNT_ID="on-this-computer-qwen-3-5-4b"
    LOCAL_MODEL="qwen3.5-4b"
    if [ -s "$ROOTFS/opt/yantrik/models/llm/yantrik-4b.gguf" ] && [ -x "$ROOTFS/usr/local/bin/llama-server" ]; then
        sudo sed -i \
            -e "s|^  api_base_url: \"\"|  api_base_url: \"http://127.0.0.1:8341/v1\"|" \
            -e "s|^  api_model: \"\"|  api_model: \"$LOCAL_MODEL\"|" \
            "$ROOTFS/opt/yantrik/config.yaml"
        grep -q "api_model: \"$LOCAL_MODEL\"" "$ROOTFS/opt/yantrik/config.yaml" \
            || fail "config.yaml did not take the local model (its llm section changed shape?)"
        for HOME_DIR in "$ROOTFS/etc/skel" "$ROOTFS/home/yantrik"; do
            sudo mkdir -p "$HOME_DIR/.config/yantrik"
            sudo tee "$HOME_DIR/.config/yantrik/providers.yaml" > /dev/null <<PROVIDERS
entries:
- id: local-llm
  name: "$LOCAL_ACCOUNT_NAME"
  provider_type: llamacpp
  base_url: http://127.0.0.1:8341/v1
  auth_type: none
  is_primary: true
  is_fallback: false
  model: $LOCAL_MODEL
PROVIDERS
            sudo tee "$HOME_DIR/.config/yantrik/ai-accounts.json" > /dev/null <<ACCOUNTS
{
  "sharing": {},
  "lane": "$LOCAL_ACCOUNT_ID/$LOCAL_MODEL"
}
ACCOUNTS
            sudo tee "$HOME_DIR/.config/yantrik/picker.json" > /dev/null <<PICKER
{
  "model": "$LOCAL_ACCOUNT_ID/$LOCAL_MODEL"
}
PICKER
            sudo chmod 600 "$HOME_DIR/.config/yantrik/providers.yaml" "$HOME_DIR/.config/yantrik/ai-accounts.json" "$HOME_DIR/.config/yantrik/picker.json"
        done
        sudo chown -R 1000:1000 "$ROOTFS/home/yantrik/.config/yantrik"
        ok "$LOCAL_ACCOUNT_NAME: an AI account, the private lane and the pick"
    else
        info "No local model in the image: none is named, and the desktop reads Not set up"
    fi
else
    info "Skipping LLM server (no offline model)"
fi

# ═══════════════════════════════════════════════════════════════
# STEP 9: Configure Calamares installer (optional)
# ═══════════════════════════════════════════════════════════════
step "[9/10] Configuring installer..."

# Check if Calamares was installed
# Calamares is gone. It cost 169 MB across 113 KDE/Qt packages to deliver a 10.8 MB
# installer that nothing on the boot path ever reached: both GRUB entries pass
# yantrik.install=true, which puts the Slint onboarding into installer mode, and
# yantrik-install.sh below is the text fallback. An OS should not carry a second
# desktop framework so that a third installer can exist.
info "Installer: Slint onboarding (GRUB default) with yantrik-install as the text fallback"

# Always install the text-based installer (used by GRUB "Install" option)
sudo cp "$SCRIPT_DIR/yantrik-install.sh" "$ROOTFS/opt/yantrik/bin/yantrik-install"
# LF, for the same reason build-release.sh normalises the bundle: copied out of a working
# tree edited on Windows, a CRLF shebang makes this installer unrunnable on the machine it
# is meant to install.
sudo sed -i 's/\r$//' "$ROOTFS/opt/yantrik/bin/yantrik-install"
sudo chmod +x "$ROOTFS/opt/yantrik/bin/yantrik-install"
sudo chroot "$ROOTFS" bash -n /opt/yantrik/bin/yantrik-install \
    || fail "yantrik-install does not parse — the ISO's only text installer would not run"
ok "Text installer ready (parses)"

# ═══════════════════════════════════════════════════════════════
# STEP 10: Build ISO image
# ═══════════════════════════════════════════════════════════════
step "[10/10] Building ISO image..."

# Enable NetworkManager
sudo chroot "$ROOTFS" systemctl enable NetworkManager 2>/dev/null || true
# ── SSH: installed, not enabled ──
#
# This used to enable sshd and force `PasswordAuthentication yes` on every image. Read it
# together with the user created in step 3 — `yantrik`, password `yantrik`, passwordless sudo —
# and what shipped was root on any machine that booted this ISO, to anyone on its network who
# could guess a password printed in the build script. The installer copies this filesystem, so
# every installed machine kept it.
#
# "For debugging" is a real need and it belongs to the person who is debugging, not to every
# stranger who downloads the image. YANTRIK_ISO_SSH=1 puts it back for a build you make for
# yourself; the default build has sshd on disk, off at boot, and no config override.
if [ "${YANTRIK_ISO_SSH:-0}" = "1" ]; then
    sudo chroot "$ROOTFS" systemctl enable ssh 2>/dev/null || true
    sudo mkdir -p "$ROOTFS/etc/ssh/sshd_config.d"
    echo "PasswordAuthentication yes" | sudo tee "$ROOTFS/etc/ssh/sshd_config.d/yantrik.conf" > /dev/null
    warn "SSH ENABLED with password auth (YANTRIK_ISO_SSH=1) — user yantrik / password yantrik."
    warn "Do not publish this image. Anyone who can reach it on a network owns it."
else
    sudo chroot "$ROOTFS" systemctl disable ssh 2>/dev/null || true
    sudo rm -f "$ROOTFS/etc/ssh/sshd_config.d/yantrik.conf"
    ok "SSH installed but not enabled (YANTRIK_ISO_SSH=1 to enable for a private build)"
fi

# Load VM display drivers at boot (VBox vmwgfx, virtio-gpu, etc.)
echo -e "vmwgfx\nvirtio-gpu\ndrm" | sudo tee "$ROOTFS/etc/modules-load.d/yantrik-display.conf" > /dev/null

# Ensure live-config uses our yantrik user instead of creating "user"
sudo mkdir -p "$ROOTFS/etc/live/config.conf.d"
sudo tee "$ROOTFS/etc/live/config.conf.d/yantrik.conf" > /dev/null <<'LIVECONF'
LIVE_USERNAME="yantrik"
LIVE_USER_FULLNAME="Yantrik"
LIVE_USER_DEFAULT_GROUPS="audio video sudo input"
LIVE_NOCONFIGS="user-setup"
LIVECONF

# Clean up chroot
sudo chroot "$ROOTFS" apt-get clean
sudo rm -rf "$ROOTFS/tmp/"*
# The build host's resolv.conf was copied in for the chroot's apt; it must not ship.
#
# It used to be replaced with "nameserver 8.8.8.8" — every machine built from this image
# resolving every name it ever looks up through Google, chosen by a build script rather than
# by the person using the machine or by the network they joined. NetworkManager is installed
# and enabled and writes this file from DHCP; leaving it as NM's symlink is both the correct
# behaviour and the one that keeps nobody's DNS queries.
sudo rm -f "$ROOTFS/etc/resolv.conf"
sudo ln -sf /run/NetworkManager/resolv.conf "$ROOTFS/etc/resolv.conf"

# One version, taken from the build that is actually in the image.
#
# `.version` used to be written from $YANTRIK_VERSION — this script's own `git describe` — while
# /opt/yantrik/BUILD came from the release bundle unpacked above. Those two agree only when the
# ISO is built in the same checkout the bundle was, and for five months $YANTRIK_VERSION was the
# literal "0.3.0" (see the note where it is set), which is how a machine ended up reporting
# `.version` 0.3.0 beside `BUILD` version=v0.1.0-179-g6fc8b13. The marker is what the desktop,
# yantrik-install.sh and yantrik-update all read, so the marker is the answer; this script's own
# describe is the fallback for an image built with no bundle at all.
#
# `|| true`: this file is script-written and may not be there, and under `set -o pipefail` a
# failing sed would abort forty minutes of debootstrap over a missing marker.
INSTALLED_VERSION="$(sed -n 's/^version=//p' "$ROOTFS/opt/yantrik/BUILD" 2>/dev/null | head -1 || true)"
[ -n "$INSTALLED_VERSION" ] || INSTALLED_VERSION="$YANTRIK_VERSION"
echo "$INSTALLED_VERSION" | sudo tee "$ROOTFS/opt/yantrik/.version" > /dev/null

# The live image says what it is. Only yantrik-install wrote /etc/os-release, so the image
# people actually download called itself "Debian GNU/Linux 13" — on the getty banner, to every
# tool that asks, and in the first line of any bug report. Same fields the installer writes,
# same source for the version. /etc/os-release is a symlink into /usr/lib on Debian; it is
# replaced, not written through, so base-files' own copy stays what the package shipped.
# VERSION_CODENAME is Debian's, from the target's own /usr/lib/os-release (never typed here): without
# it lsb_release says n/a and unattended-upgrades' ${distro_codename} matches no origin (#1681).
# codename-guard:begin
DEBIAN_CODENAME="$(sed -n 's/^VERSION_CODENAME=//p' "$ROOTFS/usr/lib/os-release" 2>/dev/null | head -1 | tr -d '"')"
case "$DEBIAN_CODENAME" in
  '') echo "WARNING: no VERSION_CODENAME in $ROOTFS/usr/lib/os-release: /etc/os-release gets none" >&2 ;;
  *[!a-z0-9]*) echo "WARNING: the codename in $ROOTFS/usr/lib/os-release is not lowercase letters and digits: /etc/os-release gets none" >&2; DEBIAN_CODENAME="" ;;
esac
# codename-guard:end
sudo rm -f "$ROOTFS/etc/os-release"
printf 'PRETTY_NAME="Yantrik OS"
NAME="Yantrik OS"
ID=yantrik
ID_LIKE=debian
VERSION_ID="%s"
HOME_URL="https://yantrikos.com"
'     "$INSTALLED_VERSION" | sudo tee "$ROOTFS/etc/os-release" > /dev/null
[ -z "$DEBIAN_CODENAME" ] || echo "VERSION_CODENAME=$DEBIAN_CODENAME" | sudo tee -a "$ROOTFS/etc/os-release" > /dev/null

# This image's /etc and /var are up to date with its /usr. Without the two stamps systemd rebuilds
# the linker's cache at every start of the live system: 6.7 s of a 20 s start (25 Dec 2026).
sudo chroot "$ROOTFS" ldconfig || true
sudo chroot "$ROOTFS" /usr/lib/systemd/systemd-update-done || true
sudo test -f "$ROOTFS/etc/.updated" || echo "WARNING: no /etc/.updated in the image: the live system will start about 7 s slower" >&2

# Unmount chroot filesystems
sudo umount "$ROOTFS/dev/pts" 2>/dev/null || true
sudo umount "$ROOTFS/dev" 2>/dev/null || true
sudo umount "$ROOTFS/proc" 2>/dev/null || true
sudo umount "$ROOTFS/sys" 2>/dev/null || true
trap - EXIT

# ── Copy kernel + initrd to ISO ──
VMLINUZ=$(ls "$ROOTFS/boot/vmlinuz-"* 2>/dev/null | head -1)
INITRD=$(ls "$ROOTFS/boot/initrd.img-"* 2>/dev/null | head -1)

if [ -z "$VMLINUZ" ] || [ -z "$INITRD" ]; then
    fail "Kernel or initrd not found in rootfs"
fi

sudo cp "$VMLINUZ" "$ISO_DIR/live/vmlinuz"
sudo cp "$INITRD" "$ISO_DIR/live/initrd"

# ── Create squashfs ──
info "Compressing rootfs (this takes a while)..."
# zstd, not xz: 8% larger, and unpacked almost three times as fast on one core (4761's image: 31 s
# against 84 s). Everything the live system reads and all of the install comes through this.
sudo mksquashfs "$ROOTFS" "$ISO_DIR/live/filesystem.squashfs" \
    -comp zstd -Xcompression-level 19 -noappend -quiet -xattrs \
    -e "$ROOTFS/boot/vmlinuz-*" \
    -e "$ROOTFS/boot/initrd.img-*"

ok "Squashfs created ($(du -h "$ISO_DIR/live/filesystem.squashfs" | cut -f1))"

# ── GRUB config (BIOS + EFI) ──
# The menu's theme and fonts, made into the image above (stage-grub-theme.sh).
sudo mkdir -p "$ISO_DIR/boot/grub/themes"
sudo cp -a "$ROOTFS/usr/share/yantrik/grub-theme" "$ISO_DIR/boot/grub/themes/yantrik"
sudo tee "$ISO_DIR/boot/grub/grub.cfg" > /dev/null <<'GRUBCFG'
set timeout=5
set default=0

insmod all_video
insmod gfxterm
insmod gfxmenu
insmod png
set gfxmode=auto
# The theme's fonts first, so the terminal draws with DejaVu Sans rather than GRUB's built-in
# font, which has ASCII and nothing else; then GRUB's own unicode font behind them.
loadfont /boot/grub/themes/yantrik/dejavusans_16.pf2
loadfont /boot/grub/themes/yantrik/dejavusans_20.pf2
loadfont /boot/grub/themes/yantrik/dejavusans_bold_28.pf2
loadfont unicode
# The theme on UEFI only. On a legacy BIOS (SeaBIOS) the themed menu ran its countdown and then
# GRUB stopped at "unaligned pointer 0x1e" instead of booting: CI's boot test of 6ebe7787 waited
# 25 minutes for a login prompt (15 Oct 2026). The same image without the theme, fonts kept,
# booted and passed all 15 checks. A BIOS machine gets the DejaVu menu without the theme.
if [ "${grub_platform}" = "efi" ]; then
    set theme=/boot/grub/themes/yantrik/theme.txt
    export theme
fi
# The terminal window GRUB loads the kernel in, after Enter, in the menu's ground: gfxterm fills
# it with black otherwise, a black rectangle over the menu for about 3 s (#820, the OVMF film).
# Only once gfxterm is up: background_color needs a video mode. UEFI only, like the theme: a BIOS
# menu has no themed ground to cover, and SeaBIOS is where GRUB's gfxterm last broke (review of
# a6c728c5). Installed machines: grub-ground, which writes it only with the theme.
if terminal_output gfxterm; then
    if [ "${grub_platform}" = "efi" ]; then
        insmod gfxterm_background
        background_color "#0e1018"
    fi
fi

# Speak on the serial line AS WELL AS the screen, and accept input from both.
# `--append`, so this adds the serial line to the screen rather than replacing it.
#
# Without this the menu exists only on a display. Every automated boot test — qemu -nographic,
# a headless VM, a server with a BMC — sees a blank serial port and cannot tell "the ISO hangs
# in GRUB" from "the ISO has no bootloader", which is the difference the test is being run to
# establish. The kernel lines already said console=ttyS0; the bootloader did not.
insmod serial
serial --unit=0 --speed=115200
terminal_output --append serial
terminal_input --append serial

set menu_color_normal=cyan/black
set menu_color_highlight=white/blue

# Entry names in plain words and in ASCII: the serial line, and a GRUB without the theme, draw
# them too (stage-grub-theme.sh selftest holds every menuentry in this script to it).
#
# `yantrik.install=true` is what yantrik-session.service reads to put the Slint onboarding into
# installer mode. Both entries used to pass it, so there was no way to boot this image and
# simply try the desktop — an ISO that can only be installed is one nobody evaluates first.
#
# The Install and Try entries draw the boot splash (plymouth, the Yantrik emblem, on the
# firmware's framebuffer via simpledrm, never on the serial line) until tty1's autologin:
# boot-unlock/theme/yantrik.script and boot-unlock/splash. The safe-graphics entry and the one
# showing every message keep plymouth off: one is the way out when graphics misbehave, the other
# shows every line, and neither should depend on a splash.
#
# From Enter to plymouth's first frame, the Install and Try entries keep the picture dark and
# still (#820, the OVMF film: a black rectangle in GRUB, then about 2 s of black with a blinking
# cursor):
# - `set gfxpayload=keep`: the kernel starts in the mode the menu was drawn in. On BIOS it would
#   otherwise start in VGA text mode, with no framebuffer for plymouth until a DRM driver loads;
#   on UEFI GRUB would shut its video down and set it up again on the way.
# - `vt.default_red=0x0e vt.default_grn=0x11 vt.default_blu=0x17`: the kernel console's black is
#   the splash's ground (#0e1117), so the moment before plymouth draws is that colour, not black.
# - `vt.global_cursor_default=0`: and no cursor blinks in it. Consoles opened after boot get their
#   cursor back (boot-unlock/splash.d/cursor.conf), and tty1 does when the crash guard writes.
# The same line as an installed machine's (installer_unlock.rs, cmdline_default). None of it is
# on the serial line, which the boot test reads, or on the last two entries.
#
# The screen is quiet in the first three: `loglevel=3` keeps the kernel's lines below errors off
# it, and `live-config.nottyautologin` stops live-config's own tty autologin, whose drop-in sorts
# after the image's and would put back the banner and "login: yantrik (automatic login)". The
# image's own session unit on tty1 is what starts the desktop.
#
# A Yantrik OS that is already on this computer comes first. The installer says "you can leave the
# disc in", and a virtual machine closes the tray again by itself at the reset: the machine that
# had just been installed started the installer again (25 Dec 2026). Whoever does want to install
# again takes the next line; nothing is erased by waiting. The installer writes the name into the
# installed /boot (installer_unpack.rs), which is a partition of its own on an encrypted disk and a
# folder otherwise. That system's own menu is read with this disc's GRUB.
insmod part_gpt
insmod part_msdos
insmod ext2
insmod regexp
# Every partition is looked at, not the first one that answers: a computer may hold two Yantrik installs, and the first found may be
# the old one. One entry for each. With one, it is the default and starts by itself; with more, nothing starts by itself (timeout -1)
# and each entry says which disk, counted in the order they were found. The first pass only counts, so that the menu's timeout is
# known before it is drawn. No unreadable partition stops the loop: a test of a file on one GRUB cannot read is simply false.
set on_disk_seen=""
for on_disk_p in (*,*); do
    if [ -f "$on_disk_p/yantrik-on-this-disk" -o -f "$on_disk_p/boot/yantrik-on-this-disk" ]; then
        set on_disk_seen="${on_disk_seen}x"
    fi
done
set on_disk_many=""
if regexp 'xx' "$on_disk_seen"; then
    set on_disk_many=1
    set timeout=-1
fi
set on_disk_nums="1 2 3 4 5 6 7 8 9"
for on_disk_p in (*,*); do
    set on_disk_cfg=""
    # The installer writes the name into the installed /boot: a partition of its own on an encrypted disk, a folder otherwise.
    if [ -f "$on_disk_p/yantrik-on-this-disk" ]; then
        set on_disk_cfg=/grub/grub.cfg
    elif [ -f "$on_disk_p/boot/yantrik-on-this-disk" ]; then
        set on_disk_cfg=/boot/grub/grub.cfg
    fi
    if [ -n "$on_disk_cfg" ]; then
        regexp --set=1:on_disk_n --set=2:on_disk_nums '^([0-9]+) ?(.*)$' "$on_disk_nums"
        set on_disk_name="Start Yantrik OS from this computer"
        if [ -n "$on_disk_many" ]; then
            set on_disk_name="Start Yantrik OS from this computer (disk $on_disk_n)"
        fi
        menuentry "$on_disk_name" "$on_disk_p" "$on_disk_cfg" {
            configfile "$2$3"
        }
    fi
done

menuentry "Install Yantrik OS" {
    set gfxpayload=keep
    linux /live/vmlinuz boot=live yantrik.install=true live-config.username=yantrik live-config.user-fullname=yantrik live-config.nottyautologin console=tty1 console=ttyS0,115200 quiet splash loglevel=3 plymouth.use-simpledrm plymouth.ignore-serial-consoles vt.global_cursor_default=0 vt.default_red=0x0e vt.default_grn=0x11 vt.default_blu=0x17
    initrd /live/initrd
}

menuentry "Try Yantrik OS without installing" {
    set gfxpayload=keep
    linux /live/vmlinuz boot=live live-config.username=yantrik live-config.user-fullname=yantrik live-config.nottyautologin console=tty1 console=ttyS0,115200 quiet splash loglevel=3 plymouth.use-simpledrm plymouth.ignore-serial-consoles vt.global_cursor_default=0 vt.default_red=0x0e vt.default_grn=0x11 vt.default_blu=0x17
    initrd /live/initrd
}

menuentry "Install Yantrik OS with safe graphics" {
    linux /live/vmlinuz boot=live yantrik.install=true live-config.username=yantrik live-config.user-fullname=yantrik live-config.nottyautologin console=tty1 console=ttyS0,115200 plymouth.enable=0 nomodeset quiet loglevel=3
    initrd /live/initrd
}

# No `quiet`, so the kernel and systemd say what they are doing on the serial line. This is
# the entry a bug report is made from, and the one an automated boot check selects.
menuentry "Try Yantrik OS, showing every boot message" {
    linux /live/vmlinuz boot=live live-config.username=yantrik live-config.user-fullname=yantrik live-config.nottyautologin console=tty1 console=ttyS0,115200 plymouth.enable=0 nomodeset systemd.log_level=info
    initrd /live/initrd
}
GRUBCFG

# ── Build ISO with grub-mkrescue (BIOS + EFI hybrid) ──
info "Creating hybrid ISO (BIOS + EFI)..."
# stderr kept. `2>/dev/null` here meant a grub-mkrescue that failed for a missing mtools or a
# missing EFI module said nothing, produced no file, and the next line died on `du` of a path
# that does not exist — forty minutes of debootstrap and apt thrown away with no reason given.
grub-mkrescue -o "$OUTPUT" "$ISO_DIR" -- -volid "YANTRIK_OS" \
    || fail "grub-mkrescue failed — no ISO was written (missing mtools, grub-efi-amd64-bin or grub-pc-bin?)"
[ -f "$OUTPUT" ] || fail "grub-mkrescue reported success but wrote no $OUTPUT"

# What was actually produced, read back off the file rather than assumed.
ISO_SIZE=$(du -h "$OUTPUT" | cut -f1)
ISO_SHA=$(sha256sum "$OUTPUT" | cut -d' ' -f1)
sha256sum "$OUTPUT" > "$OUTPUT.sha256"
# Asked of the rootfs's own dpkg database rather than through a chroot: by this point /proc
# and /dev have been unmounted, and this is the same answer without needing them back.
PKG_COUNT=$(dpkg-query --admindir="$ROOTFS/var/lib/dpkg" -f '${binary:Package}\n' -W 2>/dev/null | wc -l)
cat > "$OUTPUT.manifest" <<ISOMANIFEST
iso=$OUTPUT
version=$YANTRIK_VERSION
built=$(date -u +%Y-%m-%dT%H:%M:%SZ)
suite=$DEBIAN_SUITE
arch=$ARCH
sha256=$ISO_SHA
size=$(stat -c%s "$OUTPUT")
debian_packages=$PKG_COUNT
yantrik_binaries=$INSTALLED
offline_llm=$INCLUDE_LLM
ssh_enabled=${YANTRIK_ISO_SSH:-0}
mind=$([ "${YANTRIK_ISO_WITHOUT_MIND:-0}" = "1" ] && echo absent || echo present)
ISOMANIFEST
ok "$PKG_COUNT Debian packages · $INSTALLED Yantrik binaries · sha256 ${ISO_SHA:0:16}…"

echo
echo -e "${CYAN}═══════════════════════════════════════════════════${NC}"
echo -e "${GREEN}  ISO built: ${BOLD}$OUTPUT${NC} ${GREEN}($ISO_SIZE)${NC}"
echo -e "${CYAN}═══════════════════════════════════════════════════${NC}"
echo
echo -e "  ${BOLD}Test with QEMU:${NC}"
echo -e "    qemu-system-x86_64 -m 4G -cdrom $OUTPUT -boot d \\"
echo -e "      -enable-kvm -display gtk -device virtio-vga"
echo
echo -e "  ${BOLD}Test with VirtualBox:${NC}"
echo -e "    1. New VM → Linux/Debian 64-bit → 4GB RAM"
echo -e "    2. Storage → IDE → Add optical → Select $OUTPUT"
echo -e "    3. Start"
echo
echo -e "  ${BOLD}Write to USB:${NC}"
echo -e "    sudo dd if=$OUTPUT of=/dev/sdX bs=4M status=progress"
echo
echo -e "  ${DIM}All packages are baked in — no internet needed for installation.${NC}"
# The command, as it is actually spelled. This said `yantrik-upgrade --check` for as long as
# the line has existed and there has never been a program by that name — so the last thing the
# ISO build told anyone was a command that ENOENTs.
echo -e "  ${DIM}Check for updates with:  yantrik-update check${NC}"
echo -e "  ${DIM}Change the channel with: yantrik-update set-channel nightly|beta|stable${NC}"
echo
