#!/usr/bin/env bash
# ═══════════════════════════════════════════════════════════════════════════════════════
# build-release.sh — package a built workspace into the tarball everything else installs
# ═══════════════════════════════════════════════════════════════════════════════════════
#
# One artifact, three consumers: the ISO unpacks it, cloud-init fetches it, and
# deploy-to-vm.sh could use it instead of rsyncing a directory. Before this existed each
# of those knew its own list of binaries, and the ISO's list was five months out of date —
# it shipped a two-binary OS with none of the agent surface, and booted a desktop that
# looked right and could do nothing.
#
# So the list is DISCOVERED, never written down. Anything executable in the release
# directory is part of the OS; a new service is packaged because it exists, not because
# someone remembered to add it here.
#
#   ./build-release.sh [--out DIR] [--models] [--no-build]
#
# --models includes the embedder and offline voice weights (~1.24 GB). Without it the tarball is
# just code, which is what a machine that already has the models wants.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
# Where cargo ACTUALLY puts things, asked of cargo rather than assumed.
#
# This used to read "${CARGO_TARGET_DIR:-$HOME/target-yantrik}/release". On a machine with
# CARGO_TARGET_DIR unset -- which is the normal case, and was the case on the build box --
# cargo writes to $PROJECT_ROOT/target/release while this script packaged $HOME/target-yantrik.
# It built one directory and shipped another, reported "29 binaries" and a green publish, and
# put a release on the server whose app binaries were five hours old. Every UI change in it was
# missing, and nothing anywhere said so.
#
# `cargo metadata` is the authoritative answer: it accounts for the environment variable, for
# build.target-dir in any .cargo/config.toml, and for the default. An explicit TARGET_DIR still
# wins, for the case where someone is packaging binaries built elsewhere on purpose.
resolve_target_dir() {
  if [ -n "${TARGET_DIR:-}" ]; then printf '%s' "$TARGET_DIR"; return; fi
  local d
  d="$(cd "$PROJECT_ROOT" && cargo metadata --format-version 1 --no-deps 2>/dev/null \
       | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
  [ -n "$d" ] || d="${CARGO_TARGET_DIR:-$PROJECT_ROOT/target}"
  printf '%s/release' "$d"
}
TARGET_DIR="$(resolve_target_dir)"
OUT_DIR="$PROJECT_ROOT/dist"
WITH_MODELS=0
DO_BUILD=1

while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT_DIR="$2"; shift 2 ;;
    --models) WITH_MODELS=1; shift ;;
    --no-build) DO_BUILD=0; shift ;;
    --publish) PUBLISH_CHANNEL="$2"; shift 2 ;;
    -h|--help) sed -n '2,22p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

say() { printf '\n\033[1m%s\033[0m\n' "$*"; }
fail() { printf '\033[31mFAIL: %s\033[0m\n' "$*" >&2; exit 1; }

if [ "$WITH_MODELS" = 1 ] && [ -n "${PUBLISH_CHANNEL:-}" ]; then
  fail "publish without --models so voice transfers stay optional and resumable"
fi

# The version, computed once here and handed to everything downstream.
#
# YANTRIK_VERSION is honoured so a caller that has already computed it — the ISO workflow does,
# for the image name — gets the identical string in the tarball, the BUILD marker and the
# binaries. A step that recomputed it could land on a different answer than the step before it:
# a tag pushed between the two is enough.
# `set -e` ends the script on a failed command substitution in an assignment, and with the error
# sent to /dev/null it ended with nothing said and status 0: a publish that reported success and
# did nothing. That is what a git worktree made on Windows looks like from WSL (its .git file
# names a C:/ path this git cannot follow). Say so instead.
if [ -z "${YANTRIK_VERSION:-}" ]; then
  VERSION="$(git -C "$PROJECT_ROOT" describe --tags --match "v[0-9]*" --always --dirty 2>&1)"     || fail "git cannot read $PROJECT_ROOT to name this build: $VERSION. A worktree made by another OS's git cannot be read here; clone it natively, or set YANTRIK_VERSION."
else
  VERSION="$YANTRIK_VERSION"
fi
[ -n "$VERSION" ] || fail "cannot determine a version — refusing to build an unidentifiable release"
STAMP="$(date -u +%Y%m%d)"
GITREV="$(git -C "$PROJECT_ROOT" rev-parse --short HEAD 2>/dev/null || echo unknown)"
NAME="yantrik-os-${VERSION}-${STAMP}-${GITREV}-linux-amd64"

if [ "$DO_BUILD" = 1 ]; then
  # Package the directory the build writes to. Not "a directory that usually is it".
  #
  # A first version of this check compared file timestamps against a marker made before the
  # build, and failed when nothing was newer. That is wrong: an up-to-date incremental build
  # legitimately rewrites nothing, and the check turned a correct no-op build into an error.
  # The invariant worth enforcing is not "files changed", it is "the directory being packaged
  # is the directory cargo writes to".
  CARGO_DIR="$(cd "$PROJECT_ROOT" && cargo metadata --format-version 1 --no-deps 2>/dev/null \
               | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/release"
  if [ -n "$CARGO_DIR" ] && [ "$CARGO_DIR" != "/release" ] && [ "$CARGO_DIR" != "$TARGET_DIR" ]; then
    fail "this build writes to $CARGO_DIR but the packaging step reads $TARGET_DIR.
   Those must be the same directory or the release ships binaries the build never touched —
   which is exactly how a green publish came to contain app binaries five hours old.
   Use --no-build if you mean to package binaries that were built elsewhere."
  fi

  say "Building the workspace"
  # One rustc in this workspace peaks near 14 GB of RSS (Slint macro expansion), so this
  # is the step that decides what machine can build a release at all.
  #
  # YANTRIK_VERSION goes in so crates/yantrik-version bakes THIS string rather than running
  # `git describe` again for itself. The binaries read the installed BUILD marker first, so the
  # baked value only shows up where there is no marker to read — but a fallback that disagrees
  # with the release it was cut from is a fourth answer waiting to be found.
  YANTRIK_SHERPA_DIR="$(bash "$SCRIPT_DIR/voice-assets.sh" sdk)" || fail "voice SDK"
  export YANTRIK_SHERPA_DIR
  ( cd "$PROJECT_ROOT" && YANTRIK_VERSION="$VERSION" RUSTFLAGS="-A warnings" cargo build --release --workspace ) \
    || fail "cargo build failed"
fi

[ -d "$TARGET_DIR" ] || fail "no release directory at $TARGET_DIR (set CARGO_TARGET_DIR)"

# The apps that are in the tree and not in this build.
#
# Discovery is the right default and it has one blind spot: a shelved app is still a workspace
# member, on purpose — it keeps compiling and cannot rot in silence — so `cargo build --workspace`
# produces its binary and `find` packages it because it exists. Shipping it would put the app back
# on every machine while the launcher refuses to open it.
#
# The list that decides what is shelved is SHELVED in crates/yantrik-ui/src/wire/dock.rs, where
# each entry carries the reason and what would bring the app back; design/shelved-2026-09-20.md
# is the account. These two names are the same names, and a test in dock.rs reads this file and
# fails if the two stop agreeing. Un-shelving an app is deleting it from both.
#
# This used to be a literal here, copied by hand out of dock.rs. It was also copied into
# deploy.sh, install.sh, scripts/package-all.sh and scripts/publish-components.sh, where it was
# never updated — so the release tarball dropped the shelved apps and every other path put them
# straight back. shelved-bins.sh reads dock.rs, so there is nothing left to copy.
SHELVED_BINS="$("$SCRIPT_DIR/shelved-bins.sh" | paste -sd' ' -)" \
  || fail "cannot determine which apps are shelved — refusing to ship a list nobody checked"

say "Discovering what the OS is made of"
echo "   from $TARGET_DIR"
# `! -name ".*"`: cargo's own `.cargo-lock` sits in the release directory with mode 755, so
# `-type f -executable` matched it and it was staged into bin/ and counted as one of the
# binaries this OS is made of. Every tarball built so far carries it.
mapfile -t BINS < <(
  find "$TARGET_DIR" -maxdepth 1 -type f -executable \
    ! -name ".*" ! -name "*.so" ! -name "*.d" ! -name "*.rlib" ! -name "build-script*" ! -name "test-*" ! -name "*-test" ! -name "bench-*" \
    ! -name boot-key \
    -printf '%f\n' | sort | grep -vxF "$(printf '%s\n' $SHELVED_BINS)"
)
[ "${#BINS[@]}" -gt 0 ] || fail "no binaries found in $TARGET_DIR"
# Mind View's title library (#239): preloaded into its nested labwc only, installed beside the
# shell. Not a binary, so the list above leaves it out.
[ -f "$TARGET_DIR/libyantrik_mind_view_title.so" ] || fail "no libyantrik_mind_view_title.so in $TARGET_DIR - Mind View would be titled labwc - WL-1"
for b in $SHELVED_BINS; do
  if [ -f "$TARGET_DIR/$b" ]; then echo "   (shelved, not shipped: $b)"; fi
done
printf '   %s\n' "${BINS[@]}" | paste -sd' ' - | fold -sw 76 | sed 's/^/   /'
echo "   ${#BINS[@]} binaries"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
ROOT="$STAGE/$NAME"
mkdir -p "$ROOT/bin" "$ROOT/config" "$ROOT/models"

say "Staging"
for b in "${BINS[@]}"; do cp "$TARGET_DIR/$b" "$ROOT/bin/$b"; done
cp "$TARGET_DIR/libyantrik_mind_view_title.so" "$ROOT/bin/libyantrik_mind_view_title.so"

# --no-build must never package the CI stand-in as a recogniser.
LC_ALL=C readelf -d "$ROOT/bin/yantrik-hearing" | grep -F 'Shared library: [libsherpa-onnx-c-api.so]' >/dev/null ||
  fail 'build with YANTRIK_SHERPA_DIR="$(bash deploy/yantrik-os/voice-assets.sh sdk)"'
if [ -f "$PROJECT_ROOT/crates/yantrik-speaking/Cargo.toml" ]; then
  [ -x "$ROOT/bin/yantrik-speaking" ] || fail "missing speaking worker"
fi
sdk="$(bash "$SCRIPT_DIR/voice-assets.sh" sdk)" || fail "voice SDK"
install -m0644 "$sdk/lib/"{libonnxruntime,libsherpa-onnx-c-api}.so "$ROOT/bin/"
install -m0644 "$SCRIPT_DIR"/voice-{runtime.sh,models.py,models.list} "$ROOT/bin/"
install -d "$ROOT/share/voice"
install -m0644 "$sdk"/ONNX-{LICENSE,ThirdPartyNotices.txt} "$SCRIPT_DIR/THIRD-PARTY-NOTICES.md" "$ROOT/share/voice/"

# The agent surface is not compiled, so binary discovery cannot find it. Without these the
# machine boots a desktop that no agent can see or drive — the exact failure the old ISO had.
for f in yos yos_web.py yos-mcp yos_mcp_web.py yos_always_asked.py yos_fold.py yos_mcp_cap.py yos_mcp_brief.py yos_mcp_kind.py release-check yantrik-mind-launch yantrik-init yantrik_landlock.py; do
  [ -f "$SCRIPT_DIR/$f" ] || fail "missing $SCRIPT_DIR/$f — the agent surface is not optional"
  cp "$SCRIPT_DIR/$f" "$ROOT/bin/$f"
  chmod +x "$ROOT/bin/$f"
done
echo "   + yos, yos-mcp, release-check"

# The browser as an app (#477): yantrik-browser serves app-browser, which `yos web` and every mind's
# web tools are clients of. A Python program, like the Blender addon, with the surface SDK vendored
# beside it in share/browser so it runs with the SDK it was released with (main.rs starts it).
[ -f "$PROJECT_ROOT/apps/browser/yantrik-browser" ] || fail "apps/browser/yantrik-browser missing — nothing could drive the browser"
install -m 0755 "$PROJECT_ROOT/apps/browser/yantrik-browser" "$ROOT/bin/yantrik-browser"
mkdir -p "$ROOT/share/browser"
cp -r "$PROJECT_ROOT/apps/browser/yantrik_browser" "$ROOT/share/browser/"   || fail "apps/browser/yantrik_browser missing — the browser service would import nothing"
cp -r "$PROJECT_ROOT/sdk/python/yantrik_surface" "$ROOT/share/browser/"   || fail "sdk/python/yantrik_surface missing — the browser service would have no surface to serve"
find "$ROOT/share/browser" -name __pycache__ -type d -prune -exec rm -rf {} +
cp "$PROJECT_ROOT/crates/yantrik-browser-ports/browsers.conf" "$ROOT/share/browser/yantrik_browser/browsers.conf" || fail "browsers.conf (the browsers' ports and profiles) did not ship"
[ -f "$ROOT/share/browser/yantrik_browser/page.js" ] && [ -f "$ROOT/share/browser/yantrik_browser/watch.js" ] || fail "the browser service's page reader (page.js, watch.js) did not ship"
echo "   + yantrik-browser (the browser's surface, with yantrik_surface vendored in share/browser)"
# The Terminal's bash integration (#1661): marks the prompt and the command; loaded only by Yantrik Terminal.
mkdir -p "$ROOT/share/terminal"
install -m 0644 "$SCRIPT_DIR/terminal-shell-integration.bash" "$ROOT/share/terminal/terminal-shell-integration.bash" || fail "no terminal-shell-integration.bash: the Terminal would not know where the prompt ends"

# The harnesses, staged by the same script as the image. The updater installs share/ with
# --delete, and before this the bundle had no share/harnesses: every update removed what the
# image had put in /opt/yantrik/share/harnesses — the manifests Settings → Minds reads, the
# installers its buttons run, and the scripts each harness unit starts.
sh "$SCRIPT_DIR/stage-harnesses.sh" "$PROJECT_ROOT" "$ROOT/share/harnesses" >/dev/null \
  || fail "the harnesses did not stage — an update would remove every harness from the machine"
echo "   + harnesses (share/harnesses: manifests, harness scripts, installers)"

# YantrikDB, every mind's memory (#677): the same tree the ISO ships at /opt/yantrik/memory, so a
# machine that gets this build by update can install a harness too. Without it in the bundle,
# VM 520 on build 1448 (updated, not imaged) had no /opt/yantrik/memory and every harness install
# stopped at "this image has no yantrikdb-mcp". Its own directory, not share/: the updater mirrors
# share/ as the desktop's files and this as root's, and the ISO copies it from this bundle.
sh "$SCRIPT_DIR/bake-memory.sh" "$ROOT/memory" >/dev/null \
  || fail "YantrikDB did not bake (bake-memory.sh) — every harness install would stop at \"no yantrikdb-mcp\""
sh "$SCRIPT_DIR/bake-memory.sh" --check "$ROOT/memory" \
  || fail "the bundle's memory/ is missing a file a harness install reads"
echo "   + memory (YantrikDB for every mind: $(du -sh "$ROOT/memory" | cut -f1), $(sed -n 's/^image-python=//p' "$ROOT/memory/VERSIONS") python)"

# The updater ships in the image so a machine can update itself. It is a script, not a
# compiled binary, so binary discovery does not find it either — and a machine that cannot
# pull the next build is a machine that gets hand-patched over ssh forever.
if [ -f "$SCRIPT_DIR/yantrik-update" ]; then
  cp "$SCRIPT_DIR/yantrik-update" "$ROOT/bin/yantrik-update"
  chmod +x "$ROOT/bin/yantrik-update"
  echo "   + yantrik-update"
  # What each subcommand takes, checked before it runs (#1103): sourced beside the updater, and
  # executable because it starts with #!.
  install -m 0755 "$SCRIPT_DIR/yantrik-update-args" "$ROOT/bin/yantrik-update-args" \
    || fail "no yantrik-update-args: the updater would not check what a command is given"
  # What install-mind requires of a Mind, the same list the image checks: sourced beside it.
  install -m 0644 "$SCRIPT_DIR/mind-capabilities.sh" "$ROOT/bin/mind-capabilities.sh" \
    || fail "no mind-capabilities.sh: install-mind would refuse every Mind"
  # The harnesses that run as the mind account (#411), sourced by the updater: without it a build
  # has no `yantrik-update harness` and Hermes would stay the person's.
  install -m 0644 "$SCRIPT_DIR/harness-isolation.sh" "$ROOT/bin/harness-isolation.sh"     || fail "no harness-isolation.sh: the updater could not move a harness to the mind account"
  install -m 0644 "$SCRIPT_DIR/yantrik-update-labwc" "$ROOT/bin/yantrik-update-labwc" \
    || fail "no yantrik-update-labwc: the updater could not install the patched labwc"
  for f in harness-sandbox.sh harness-isolation-room.sh; do install -m 0644 "$SCRIPT_DIR/$f" "$ROOT/bin/$f" || fail "no $f: harness-isolation.sh sources it"; done
  # The bridge rule the updater sources to hand the mind a new yos-mcp after an update (#1102).
  # Missing would be tolerable by design — the updater warns and carries on — but a bundle that
  # never shipped it is a build that quietly gives every updated machine the old hint-only path.
  install -m 0644 "$SCRIPT_DIR/yantrik-harness-bridge.sh" "$ROOT/bin/yantrik-harness-bridge.sh" \
    || fail "no yantrik-harness-bridge.sh: an update could not give the mind the new bridge"
  # And the rule for the harnesses' own code (#1394): restarts each harness unit whose code the
  # update replaced. Sourced by the updater beside the bridge rule, which it reuses.
  install -m 0644 "$SCRIPT_DIR/yantrik-harness-units.sh" "$ROOT/bin/yantrik-harness-units.sh" \
    || fail "no yantrik-harness-units.sh: an update could not restart the harnesses on their new code"
  # The check the updater runs on the release manifest before it reads a field of it (#537),
  # and the public keys it trusts. Beside the updater, in the root-owned bin/ and share/, so
  # nothing the desktop's account can write decides who may sign an update. A build with no
  # nightly key would leave every machine that installs it unable to update from nightly, so it
  # stops here: the keys are made with update-keys/new-key.sh and committed as <scope>.<id>.pub.
  install -m 0755 "$SCRIPT_DIR/yantrik-update-verify" "$ROOT/bin/yantrik-update-verify" \
    || fail "no yantrik-update-verify: the updater would refuse every update it was offered"
  mkdir -p "$ROOT/share/update-keys"
  for pub in "$SCRIPT_DIR"/update-keys/*.pub; do
    [ -f "$pub" ] || continue
    openssl pkey -pubin -in "$pub" -noout >/dev/null 2>&1 || fail "$pub is not a public key"
    install -m 0644 "$pub" "$ROOT/share/update-keys/$(basename "$pub")"
  done
  install -m 0644 "$SCRIPT_DIR/update-keys/revoked.sha256" "$ROOT/share/update-keys/revoked.sha256" \
    || fail "no update-keys/revoked.sha256: the revocation list must ship, even when empty"
  # A revocation line that revokes nothing (upper-case hex, an indent, a cut hash) is a mistake
  # that would only show during the next incident: refuse it here.
  # grep finding nothing is the healthy case: `|| true`, or `set -o pipefail` ends the build there.
  badrev="$( { grep -vE '^[[:space:]]*(#.*)?$|^[0-9a-f]{64}([[:space:]].*)?$' "$SCRIPT_DIR/update-keys/revoked.sha256" || true; } | head -n 1)"
  [ -z "$badrev" ] || fail "update-keys/revoked.sha256 has a line that is not a revocation: $badrev"
  for pub in "$ROOT"/share/update-keys/*.pub; do
    fp="$("$SCRIPT_DIR/yantrik-update-verify" fingerprint "$pub")"
    ! grep -qE "^$fp" "$SCRIPT_DIR/update-keys/revoked.sha256" || fail "$(basename "$pub") is revoked in update-keys/revoked.sha256 and still ships"
  done
  # A key is trusted by the scope in its file name, so one key under both scopes would give a
  # nightly key the reach of the release key.
  dups="$(for pub in "$ROOT"/share/update-keys/*.pub; do "$SCRIPT_DIR/yantrik-update-verify" fingerprint "$pub"; done | sort | uniq -d)"
  [ -z "$dups" ] || fail "the same update key is committed twice under different names: $dups"
  compgen -G "$ROOT/share/update-keys/nightly.*.pub" >/dev/null \
    || fail "no deploy/yantrik-os/update-keys/nightly.<id>.pub: machines that install this build could not verify a nightly update. Make one with update-keys/new-key.sh"
  echo "   + yantrik-update-verify, share/update-keys ($(ls "$ROOT/share/update-keys" | tr '\n' ' '))"
else
  echo "   (no yantrik-update script found — image will not self-update)"
fi
# What the text installer and cloud-init's first boot run around the updater's
# migrate-ownership, so a machine never comes out with a tree its user can write (#397).
cp "$SCRIPT_DIR/yantrik-lockdown" "$ROOT/bin/yantrik-lockdown" \
  || fail "no yantrik-lockdown: an installed machine could keep a tree its user can write"
chmod +x "$ROOT/bin/yantrik-lockdown"
echo "   + yantrik-lockdown"

# The session script. It decides what environment every program on this desktop inherits,
# and it used to live only inside cloud-init's write_files -- written once at provision
# time and unfixable thereafter. Shipping it here is what makes the session updatable.
if [ -f "$SCRIPT_DIR/yantrik-session" ]; then
  cp "$SCRIPT_DIR/yantrik-session" "$ROOT/bin/yantrik-session"
  chmod +x "$ROOT/bin/yantrik-session"
  echo "   + yantrik-session"
  # What the session runs in the shell's place, so a crash brings the shell back (#247).
  cp "$SCRIPT_DIR/yantrik-shell" "$ROOT/bin/yantrik-shell"
  chmod +x "$ROOT/bin/yantrik-shell"
  echo "   + yantrik-shell"
  # The chrome copy the session runs at login and the updater runs as the person after an update
  # that changed the keys (#854).
  cp "$SCRIPT_DIR/yantrik-session-chrome" "$ROOT/bin/yantrik-session-chrome"
  chmod +x "$ROOT/bin/yantrik-session-chrome"
  echo "   + yantrik-session-chrome"
  # The root-owned session start (#548): the one script every installer and the updater run, the
  # migration yantrik-update's reconcile_session_start runs, and the files they put in place.
  for f in yantrik-session-install yantrik-session-reconcile; do
    cp "$SCRIPT_DIR/$f" "$ROOT/bin/$f"
    chmod +x "$ROOT/bin/$f"
    echo "   + $f"
  done
  mkdir -p "$ROOT/share/session"
  cp "$SCRIPT_DIR/session/"* "$ROOT/share/session/"
  echo "   + the session unit and its files"
else
  fail "missing $SCRIPT_DIR/yantrik-session -- a release without a session does not boot"
fi

# The config a release carries is the public default: no name, no private address, the model
# endpoint on loopback. It used to be config/yantrik-ollama.yaml, the DEV config, which names an
# address on the author's LAN as the model endpoint and the author in the system prompt — right
# for the machine it was written for, and on a stranger's install a mind pointed at an address
# it cannot reach, greeting them by someone else's name. The reason given for leaving it was
# that the nightly channel feeds the author's own VMs; but `yantrik-update` installs bin/ and
# share/ and never touches an installed machine's config.yaml, so nothing of theirs depended on
# it. A first install that does want another config says so: YANTRIK_RELEASE_CONFIG=<path>.
RELEASE_CONFIG="${YANTRIK_RELEASE_CONFIG:-$SCRIPT_DIR/config-default.yaml}"
cp "$RELEASE_CONFIG" "$ROOT/config.yaml"   || fail "missing $RELEASE_CONFIG -- a release without a config does not start"
echo "   + config.yaml  ($(basename "$RELEASE_CONFIG"))"

# Checked all the same, because the override exists and a release is a thing that leaves.
if [ -f "$ROOT/config.yaml" ]; then
  LEAKS="$(grep -nE '192\.168\.|10\.[0-9]+\.[0-9]+\.[0-9]+|172\.(1[6-9]|2[0-9]|3[01])\.|[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}|(api[_-]?key|token|secret)[[:space:]]*:' "$ROOT/config.yaml" || true)"
  if [ -n "$LEAKS" ]; then
    printf '   \033[33m!\033[0m config.yaml in this tarball is not fit to publish:\n'
    printf '%s\n' "$LEAKS" | sed 's/^/       /'
    printf '       (set by YANTRIK_RELEASE_CONFIG; do not publish this tarball)\n'
  fi
fi

# The desktop's own chrome. Without these the compositor runs on stock defaults and draws a
# light-grey title bar, in a font this OS does not use, around every one of its dark apps — the
# most-seen pixels on the machine, and the last ones anybody thought to own. The session script
# installs them on start; they ship here because a release that cannot dress its own windows is
# not a release of this OS.
mkdir -p "$ROOT/share/labwc" "$ROOT/share/fonts"
cp "$PROJECT_ROOT/config/labwc/rc.xml" "$ROOT/share/labwc/rc.xml"
# The window menu, with its Snap layouts (the regions rc.xml defines).
cp "$PROJECT_ROOT/config/labwc/menu.xml" "$ROOT/share/labwc/menu.xml"
cp "$PROJECT_ROOT/config/labwc/themerc" "$ROOT/share/labwc/themerc"
# The titlebar buttons, which labwc loads from the theme directory in place of its built-in
# six-by-six bitmaps. Rendered by scripts/render-window-buttons.py. Not optional decoration: the
# built-ins lit 64 pixels between the three of them on this palette, which is how a machine
# comes to have no visible way to close a window.
cp "$PROJECT_ROOT/config/labwc/"*.png "$ROOT/share/labwc/" 2>/dev/null \
  || fail "no titlebar button icons in config/labwc — run scripts/render-window-buttons.py"
# The font configuration of yantrik-y (Y Anywhere, #1459). Static and root-owned: yantrik-y points
# FONTCONFIG_FILE at it only if it and its directory are root-owned and closed to group and others
# (crates/yantrik-y/src/fonts.rs). Root-owned directories only, a root-owned cache, no <include>:
# nothing of the person's is read, and the cache is read, never written, as the person.
mkdir -p "$ROOT/share/yantrik-y"
cat > "$ROOT/share/yantrik-y/fonts.conf" <<'FONTS_EOF'
<?xml version="1.0"?>
<fontconfig>
<dir>/usr/share/fonts</dir>
<dir>/opt/yantrik/share/fonts</dir>
<cachedir>/var/cache/fontconfig</cachedir>
</fontconfig>
FONTS_EOF
chmod 0644 "$ROOT/share/yantrik-y/fonts.conf"
echo "   + share/yantrik-y/fonts.conf"
# What starts with the desktop: the polkit agent, and the note saying why no notification
# daemon is started beside it — the notifications service holds that bus name.
cp "$PROJECT_ROOT/config/labwc/autostart" "$ROOT/share/labwc/autostart"
# Mind View's own compositor (#239): the nested labwc a mind's apps are drawn in. yantrik-ui runs
# it with -C on this directory; without it, a mind's apps open on the person's desktop as before.
# polkit rules the desktop needs (#397): installed into /etc/polkit-1/rules.d by the image and by
# `yantrik-update reconcile` on machines already installed.
mkdir -p "$ROOT/share/polkit"
cp "$PROJECT_ROOT/config/polkit/"*.rules "$ROOT/share/polkit/"
# Kernel settings the desktop relies on (#414): Yama ptrace_scope 1, so nothing a mind starts can
# attach to the shell. Installed into /etc/sysctl.d by the image and by `yantrik-update reconcile`.
mkdir -p "$ROOT/share/sysctl"
cp "$PROJECT_ROOT/config/sysctl/"*.conf "$ROOT/share/sysctl/"
# Chromium's no-phone-home policy (#1175) and the one script that installs it: the image builds
# and `yantrik-update reconcile` both run it, so an installed machine gets the file too.
mkdir -p "$ROOT/share/chromium"
cp "$SCRIPT_DIR/chromium-managed-policy.json" "$ROOT/share/chromium/yantrik-no-phone-home.json"
cp "$SCRIPT_DIR/chromium-flags.conf" "$ROOT/share/chromium/yantrik-chromium-flags.conf"
cp "$SCRIPT_DIR/stage-chromium-policy.sh" "$ROOT/share/chromium/stage-chromium-policy.sh"
cp "$SCRIPT_DIR/disable-chromium-firstrun.sh" "$ROOT/share/chromium/disable-chromium-firstrun.sh"
# Where a short container image name resolves (#401): Docker Hub, as with docker, so the Container
# Manager's Pull of "nginx" works on podman. Installed into /etc/containers/registries.conf.d by
# the image and by `yantrik-update reconcile`.
mkdir -p "$ROOT/share/containers"
cp "$PROJECT_ROOT/config/containers/"*.conf "$ROOT/share/containers/"
# The interactive shell's defaults (#401): completion, a git-aware prompt, mise. Sourced from the
# ~/.bashrc the image's /etc/skel gives each new account, as that account; never installed as root.
mkdir -p "$ROOT/share/shell"
cp "$PROJECT_ROOT/config/shell/bashrc" "$ROOT/share/shell/bashrc"
# Root helpers (#397): installed root-owned into /usr/lib/yantrik by the image and by
# `yantrik-update reconcile` — never run from /opt/yantrik, which its user can write.
# What goes in is root-helpers.list's `ship` lines, the same list the image builds and the updater
# read (#1269): a helper an image installs and the bundle lacks is not held to a hash, and the
# cloud image never gets it. check-root-helpers.sh runs this same step in CI and holds it to the list.
bash "$SCRIPT_DIR/bundle-root-helpers.sh" "$ROOT" || fail "the root helpers did not go into the bundle (bundle-root-helpers.sh)"
# The system units minds run under, as their own account (#411): installed root's, hash-checked,
# into /etc/systemd/system by `yantrik-update`; enabled by `yantrik-update migrate-minds`.
mkdir -p "$ROOT/share/systemd"
cp "$PROJECT_ROOT/config/systemd/"*.service "$ROOT/share/systemd/"
# The sleep guard's unit (#1609): its script is a root helper (root-helpers.list); the unit goes
# the same way as the minds', and `yantrik-update` enables it (it is wanted by sleep.target).
cp "$SCRIPT_DIR/yantrik-sleep-guard.service" "$ROOT/share/systemd/"
# The root of the Minds' workshops (#1124): root's, made at every boot, installed by `yantrik-update`.
mkdir -p "$ROOT/share/tmpfiles.d"
cp "$PROJECT_ROOT/config/tmpfiles.d/yantrik-workshops.conf" "$ROOT/share/tmpfiles.d/"
# The boot menu's theme, with its fonts, made by the same script as the image's
# /usr/share/yantrik/grub-theme (#835). A machine installed from an image older than that (VM 541,
# 12 Oct) has no theme anywhere; `yantrik-update` copies this one into /boot/grub/themes/yantrik
# as root when it moves an old installer's menu to gfxterm on UEFI, so it is hash-listed below.
sh "$SCRIPT_DIR/stage-grub-theme.sh" "$ROOT/share/grub-theme" >/dev/null \
  || fail "the boot menu's theme did not stage (stage-grub-theme.sh needs grub-mkfont and fonts-dejavu-core) — an update would leave an old machine's menu unthemed"
echo "   + share/grub-theme (the boot menu's theme and fonts)"

# The existing encrypted install gets this one script from boot-unlock.
install -m 0644 "$SCRIPT_DIR/boot-unlock/quiet-keys" "$SCRIPT_DIR/quiet_keys_update.py" "$ROOT/share/" \
  || fail "the disk password update could not be staged"
# The one-password start's key (#2065). boot-key is the initramfs's program, not the desktop's: it is
# kept out of bin/ and carried in share/boot-unlock/, where the image build (build-debian-iso.sh) takes
# it from into /usr/lib/yantrik/boot-unlock. Nothing on an installed machine puts it anywhere: the
# updater never creates a file there, so an updated machine keeps its initramfs as it is.
if [ -x "$TARGET_DIR/boot-key" ]; then
  install -d -m 0755 "$ROOT/share/boot-unlock" && install -m 0755 "$TARGET_DIR/boot-key" "$ROOT/share/boot-unlock/boot-key" \
    || fail "boot-key could not be staged"
else
  fail "no boot-key in $TARGET_DIR (cargo build --release -p yantrik-boot-key) — an image made from this bundle would ask for the password twice"
fi
# The file that says this desktop reads `typed <user> <key>` (consume gives the key only when it is in
# /opt/yantrik/share, root-owned): never in a bundle whose shell does not parse that line (#2077), and
# gone after a rollback to a desktop without it. It is read as a marker; its text is for people.
grep -q 'typed <account> <64 digits of the key>' "$PROJECT_ROOT/crates/yantrik-ui/src/boot_unlock.rs" \
  || fail "this tree's shell does not read the longer line from boot-unlock/consume — the bundle must not say that it does"
printf 'This desktop reads the answer "typed <user> <64 hex digits>" of boot-unlock/consume (#2065).\n' > "$ROOT/share/reads-boot-key"
chmod 0644 "$ROOT/share/reads-boot-key"
# The Debian packages every Yantrik machine has (#854): the list the image installs, which
# `yantrik-update` reads after an apply to install whatever an older machine lacks. Root acts on
# it (apt), so it is hash-listed below like everything else root installs from share/.
install -m 0644 "$SCRIPT_DIR/packages.list" "$ROOT/share/packages.list"
# The packages this OS patches (#872): labwc with the window switcher renderer, built from the
# reviewed patch by packaging/labwc/build-deb.sh (CI runs it in debian:trixie before this). Root
# installs them (apt in `yantrik-update` reconcile, dpkg in the image build), so they are
# hash-listed below. Without one, Alt+Tab is labwc's own OSD; YANTRIK_REQUIRE_DEBS=1 (CI) makes
# that a failure, so a published build never quietly ships without it.
debs_found=0
for deb in "$PROJECT_ROOT/packaging/labwc/dist/"*.deb; do
  [ -f "$deb" ] || continue
  mkdir -p "$ROOT/share/debs"
  install -m 0644 "$deb" "$ROOT/share/debs/$(basename "$deb")"
  debs_found=$((debs_found + 1))
  echo "   + share/debs/$(basename "$deb")"
done
if [ "$debs_found" = 0 ]; then
  [ "${YANTRIK_REQUIRE_DEBS:-0}" = 1 ]     && fail "no patched labwc in packaging/labwc/dist (packaging/labwc/build-deb.sh builds it) — Alt+Tab would be labwc's own"
  echo "   (no patched labwc in packaging/labwc/dist: this build keeps labwc's own Alt+Tab)"
fi
# What the updater installs as root, by content: every file under share/ it copies into /usr/lib,
# /etc/polkit-1, /etc/sysctl.d, /etc/containers, /etc/chromium, /etc/systemd/system, /etc/yantrik (the
# session start, #548) or /boot/grub/themes, and the
# package list it runs apt from, with its sha256. It rides in bin/, which the
# updater installs with plain cp as root, so it is root's on the machine whoever could write
# share/; the updater installs nothing as root whose hash is not in it (#419).
# An empty directory among these leaves its glob as it is, and sha256sum fails the build; only
# debs/ may be empty (a build without the patched labwc), so it is listed on its own, and so is
# what root-helpers.list carries `within` a directory (hidden, so no helper glob takes it, #2071).
(cd "$ROOT/share" && sha256sum packages.list quiet-keys quiet_keys_update.py reads-boot-key root-helpers.list update-keys/* root-helpers/* polkit/* sysctl/* containers/* chromium/* systemd/* grub-theme/* session/* labwc/rc.xml labwc/menu.xml labwc/autostart \
   && { ! compgen -G 'debs/*.deb' >/dev/null || sha256sum debs/*.deb; } \
   && { ! compgen -G 'root-helpers/.within/*/*' >/dev/null || sha256sum root-helpers/.within/*/*; }) > "$ROOT/bin/yantrik-root-files.sha256"
[ "$(wc -l < "$ROOT/bin/yantrik-root-files.sha256")" -ge 4 ] || fail "the root-files list is short: $(cat "$ROOT/bin/yantrik-root-files.sha256")"
# A helper in the bundle with no hash here is refused by every machine, and the updater then removes its installed copy (#1269).
for h in "$ROOT/share/root-helpers/"*; do grep -qE "^[0-9a-f]{64} [ *]root-helpers/$(basename "$h")$" "$ROOT/bin/yantrik-root-files.sha256" || fail "share/root-helpers/$(basename "$h") is not in the root-files list: every update would remove it from the machine"; done  # root-helpers:guard
mkdir -p "$ROOT/share/labwc-mind"
cp "$PROJECT_ROOT/config/labwc-mind/rc.xml" "$ROOT/share/labwc-mind/rc.xml"
cp "$PROJECT_ROOT/config/labwc-mind/empty.png" "$ROOT/share/labwc-mind/empty.png"
# A door's own labwc (#1444): not Mind View's, and with nothing in it that runs a program.
mkdir -p "$ROOT/share/labwc-door"
cp "$PROJECT_ROOT/config/labwc-door/rc.xml" "$PROJECT_ROOT/config/labwc-door/menu.xml" "$PROJECT_ROOT/config/labwc-door/empty.png" "$ROOT/share/labwc-door/"

# The models yantrik-ocr reads a display's text with (#257), in share/ocr where it looks. Fetched
# once into a cache and pinned by hash: a model is code the shell runs on the person's screen, and
# one that changed under the same name must stop the build, not ship.
OCR_CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/yantrik-release/ocr"
mkdir -p "$OCR_CACHE" "$ROOT/share/ocr"
for pinned in   "text-detection.rten f15cfb56bd02c4bf478a20343986504a1f01e1665c2b3a0ad66340f054b1b5ca"   "text-recognition.rten e484866d4cce403175bd8d00b128feb08ab42e208de30e42cd9889d8f1735a6e"; do
  read -r model want <<< "$pinned"
  if ! printf '%s  %s
' "$want" "$OCR_CACHE/$model" | sha256sum -c --quiet >/dev/null 2>&1; then
    # Our mirror first: upstream's bucket has answered 403 to everything since 27 Oct 2026, and
    # its files are byte-identical to the mirror's. The pin below decides, whichever answered.
    fetched=""
    for source in "https://github.com/yantrikos/yantrik-os/releases/download/ocr-models-1"                   "https://ocrs-models.s3-accelerate.amazonaws.com"; do
      if curl -fsSL --retry 3 -o "$OCR_CACHE/$model.part" "$source/$model"; then fetched=$source; break; fi
    done
    [ -n "$fetched" ] || fail "could not fetch the OCR model $model from the mirror or upstream"
    printf '%s  %s
' "$want" "$OCR_CACHE/$model.part" | sha256sum -c --quiet >/dev/null 2>&1       || fail "the OCR model $model does not match its pinned sha256; not shipping it"
    mv "$OCR_CACHE/$model.part" "$OCR_CACHE/$model"
  fi
  cp "$OCR_CACHE/$model" "$ROOT/share/ocr/$model"
  # The copy that ships is the one checked, not the cache it came from.
  printf '%s  %s\n' "$want" "$ROOT/share/ocr/$model" | sha256sum -c --quiet >/dev/null 2>&1 \
    || fail "the staged OCR model $model does not match its pinned sha256"
done
[ -f "$ROOT/bin/yantrik-ocr" ] || fail "no yantrik-ocr in the build — a window with no tree could not be read"
echo "   + share/ocr (the text reader's models)"
# Barlow is embedded in each app binary, which the compositor cannot read a font out of, so the
# same files also ship loose for fontconfig.
cp "$PROJECT_ROOT/crates/yantrik-design-tokens/slint/fonts/"*.ttf "$ROOT/share/fonts/"
# The applications this OS ships, as .desktop entries.
#
# They existed in the repository and were installed nowhere, so the launcher -- the "all
# applications" view -- listed fourteen shell screens, Chromium, Vim and Print Settings, and
# not one of the sixteen apps this OS is made of. Photographed saying "Search 17 applications"
# with no Notes, no Mail, no Terminal in it.
#
# They go under $ROOT/share so the session can add /opt/yantrik/share to XDG_DATA_DIRS and the
# ordinary freedesktop scan finds them. No root, no writing into /usr, and the same mechanism
# every other application on the machine uses.
#
# A shelved app's entry stays in the repository and is not installed. An installed entry is all
# the launcher needs to list an app -- the catalogue rescans the applications directories every
# time it opens -- so shipping one for an app the shell refuses to open would put the tile back
# on the screen and leave the click doing nothing.
#
# Which entries those are is shipped-desktop-files.sh's answer, the same one deploy-to-vm.sh
# ships, so a release and a developer's deploy cannot install different sets.
mkdir -p "$ROOT/share/applications"
SHIPPED_DESKTOP="$("$SCRIPT_DIR/shipped-desktop-files.sh")" \
  || fail "could not tell which .desktop files ship (shipped-desktop-files.sh)"
while IFS= read -r f; do
  cp "$f" "$ROOT/share/applications/"
done <<< "$SHIPPED_DESKTOP"
[ -n "$(ls -A "$ROOT/share/applications" 2>/dev/null)" ] \
  || fail "no .desktop files to ship — the launcher would not list this OS's own apps"
echo "   + $(ls "$ROOT/share/applications" | wc -l) application entries"

# The icon those entries name.
#
# Every one of them says `Icon=yantrik`, and until this the machine had no file by that name
# anywhere on the icon path — so sixteen correct .desktop entries drew sixteen blank tiles.
# An Icon= key that resolves to nothing does not fall back to a generic icon; it falls back
# to a hole.
#
# It goes under $ROOT/share/icons, beside share/applications, because the session puts
# /opt/yantrik/share on XDG_DATA_DIRS and the freedesktop icon lookup walks
# $XDG_DATA_DIRS/icons/hicolor/<size>/apps/<name>. Same directory, same mechanism, no root
# and nothing written into /usr. The SVG is what a scalable theme wants; the three PNGs are
# for the toolkits that will not read one.
ICONS="$ROOT/share/icons/hicolor"
mkdir -p "$ICONS/scalable/apps"
cp "$PROJECT_ROOT/brand/yantrik-icon.svg" "$ICONS/scalable/apps/yantrik.svg" \
  || fail "brand/yantrik-icon.svg missing — the apps would ship with an Icon= that resolves to nothing"
for px in 48 128 256; do
  mkdir -p "$ICONS/${px}x${px}/apps"
  cp "$PROJECT_ROOT/brand/yantrik-icon-${px}.png" "$ICONS/${px}x${px}/apps/yantrik.png" \
    || fail "brand/yantrik-icon-${px}.png missing — run: python3 brand/render.py"
done
echo "   + app icon (svg + 48/128/256) as hicolor 'yantrik'"

# The Blender addon and its bootstrap.
#
# Blender itself is not built or shipped here — it is a program the machine has, or does
# not. What the release carries is the half that makes it an app of this desktop:
# bootstrap.py, which the launcher starts Blender with; the yantrik_blender addon the
# bootstrap imports, which binds app-blender.sock and answers app.describe / app.act like
# every app this OS builds; and the surface SDK (sdk/python/yantrik_surface) the addon is
# built on, vendored beside it. Vendored rather than installed into a site-packages, because
# a blender.org build runs its own Python that sees no system packages, and so that the addon
# always runs with the SDK it was released with. The dock route (Launch::Blender in
# wire/dock.rs) and the .desktop entry both name this exact path; if this block moves, both
# move with it.
mkdir -p "$ROOT/share/blender"
cp "$PROJECT_ROOT/apps/blender/bootstrap.py" "$ROOT/share/blender/bootstrap.py" \
  || fail "apps/blender/bootstrap.py missing — the launcher would open Blender with no way to talk to it"
cp -r "$PROJECT_ROOT/apps/blender/addon/yantrik_blender" "$ROOT/share/blender/" \
  || fail "apps/blender/addon/yantrik_blender missing — the bootstrap would import nothing"
cp -r "$PROJECT_ROOT/sdk/python/yantrik_surface" "$ROOT/share/blender/" \
  || fail "sdk/python/yantrik_surface missing — the Blender addon would have no surface to serve"
find "$ROOT/share/blender" -name __pycache__ -type d -prune -exec rm -rf {} +
echo "   + blender control-surface addon (bootstrap + yantrik_blender + yantrik_surface SDK)"

# The agent catalog's shipped roles (design/desk-and-mind-2026-09-23.md, section 5): Researcher,
# Planner, Coder, Reviewer, Red team, Writer, Chair, Scribe. The shell has the same files compiled
# in (crates/yantrik-ui/src/agents/catalog.rs); these copies are the image's layer over them, and
# what a person reads and copies into ~/.config/yantrik/agents/ to make a role their own.
mkdir -p "$ROOT/share/agents"
cp "$PROJECT_ROOT/config/agents/"*.toml "$ROOT/share/agents/" \
  || fail "config/agents/*.toml missing — the image would ship no agent catalog of its own"
echo "   + $(ls "$ROOT/share/agents" | wc -l) agent catalog roles"

echo "   + labwc theme and $(ls "$ROOT/share/fonts" | wc -l) fonts"

# ── Nothing in this bundle may have CRLF line endings ──
#
# The scripts above — yos, yos-mcp, yantrik-update, yantrik-session, the labwc autostart — are
# copied verbatim out of a working tree that is edited on Windows. A `#!/usr/bin/env python3`
# line ending in CR names an interpreter called `python3\r`, which does not exist, so the file
# is installed, is executable, and fails on its first line with "no such file or directory".
# This has already shipped once: .gitattributes carries the account of it.
#
# git's eol=lf does not save us here. The blobs in this repository were committed with CRLF
# before those attributes existed, and checkout converts LF to the platform ending — it does
# not strip CRs that are already in the blob. So the check has to be on the bytes being packed.
#
# Stripped rather than failed: refusing to build would block every release made from a Windows
# checkout, which is most of them. Named out loud, so it is a thing someone can go and fix at
# the source rather than a silent repair that runs forever.
say "Checking line endings"
CRLF_FIXED=""
for f in "$ROOT/bin/"* "$ROOT/share/labwc/autostart"; do
  [ -f "$f" ] || continue
  # Text only: the compiled binaries are full of 0x0d and must not be touched.
  head -c 2 "$f" | grep -q '^#!' || continue
  if grep -qU $'\r' "$f" 2>/dev/null; then
    sed -i 's/\r$//' "$f"
    CRLF_FIXED="$CRLF_FIXED $(basename "$f")"
  fi
done
if [ -n "$CRLF_FIXED" ]; then
  printf '   \033[33m!\033[0m CRLF stripped from:%s\n' "$CRLF_FIXED"
  printf '       These would have been installed unrunnable. Fix at the source:\n'
  printf '       git add --renormalize . && git commit\n'
else
  echo "   all shipped scripts are LF"
fi

if [ "$WITH_MODELS" = 1 ]; then
  say "Including models"
  bash "$SCRIPT_DIR/voice-assets.sh" image "$ROOT/models"
  for m in embedder; do
    if [ -d "/opt/yantrik/models/$m" ]; then
      cp -r "/opt/yantrik/models/$m" "$ROOT/models/$m"
      echo "   $m ($(du -sh "$ROOT/models/$m" | cut -f1))"
    else
      echo "   $m not present locally — skipped"
    fi
  done
fi

# A manifest, so a running machine can say what it is. "Which build is this?" was
# unanswerable on the VM all day; a version string in a file costs nothing and settles it.
#
# ── No update.conf in the bundle, and no `channel=` in this marker ──
#
# Considered and rejected. The bundle is built once and can be published to more than one
# channel — `--publish` is a separate step further down this same script, and it can be run
# twice against the same tarball. A channel name baked in here would be right for whichever
# channel it was published to first and a lie for every other one, and it would be a lie that
# `yantrik-update` believes: the updater falls back to BUILD's `channel=` when update.conf is
# silent, so a wrong value here is worse than no value.
#
# The channel is known by the thing that DOWNLOADS the bundle, because it downloaded it from a
# channel URL. cloud-init derives it from YANTRIK_RELEASE_URL and writes update.conf;
# yantrik-install.sh derives it from the image it installed; the ISO build writes it outright.
# `yantrik-update apply` adds `channel=` to BUILD when it installs, because at that moment it
# does know. Nobody guesses.
cat > "$ROOT/BUILD" <<EOF
name=$NAME
version=$VERSION
git=$GITREV
built=$(date -u +%Y-%m-%dT%H:%M:%SZ)
binaries=${#BINS[@]}
models=$([ "$WITH_MODELS" = 1 ] && echo included || echo excluded)
EOF

# ── What changed ──
#
# Every build carries its own changelog: the non-merge commit subjects since the build that was
# published before it. It lands at share/CHANGELOG.md in the payload, so an installed machine
# has it at /opt/yantrik/share/CHANGELOG.md, where the About screen reads it and a person can
# `cat` it. The Discord announcement and the workflow summary print the same list.
#
# "Since the previous build" is a fact the ISO workflow knows — its `decide` job reads the
# channel's latest.json and hands the git hash in as YANTRIK_PREVIOUS. A local build has no such
# fact; it falls back to the last tag, and failing that to the last forty changes, and says which
# it did in the file rather than presenting a guess as a range.
PREVIOUS="${YANTRIK_PREVIOUS:-}"
if [ -z "$PREVIOUS" ]; then
  PREVIOUS="$(git -C "$PROJECT_ROOT" describe --tags --match "v[0-9]*" --abbrev=0 HEAD~1 2>/dev/null || true)"
fi
if [ -n "$PREVIOUS" ] && git -C "$PROJECT_ROOT" rev-parse -q --verify "$PREVIOUS^{commit}" >/dev/null 2>&1; then
  CHANGE_RANGE="$PREVIOUS..HEAD"
  CHANGE_SINCE="since $PREVIOUS"
else
  CHANGE_RANGE="-n 40"
  CHANGE_SINCE="the last 40 changes (no previous build was known when this was built)"
fi
mkdir -p "$ROOT/share"
{
  echo "# What changed in $VERSION"
  echo
  echo "_${CHANGE_SINCE}; built $(date -u +%Y-%m-%d), git $GITREV._"
  echo
  # git stops at 200 itself rather than being cut off by `head`: under `set -o pipefail`, head
  # closing the pipe early kills git with SIGPIPE, the pipeline exits 141 and `set -e` ends the
  # whole build with no message, as soon as more than 200 changes lie since the previous tag
  # (608 did on 24 September). A later `-n` in CHANGE_RANGE (the no-tag case) still wins.
  # shellcheck disable=SC2086
  git -C "$PROJECT_ROOT" log --no-merges --format='- %s' -n 200 $CHANGE_RANGE 2>/dev/null
} > "$ROOT/share/CHANGELOG.md"
echo "   + share/CHANGELOG.md ($(grep -c '^- ' "$ROOT/share/CHANGELOG.md") changes, $CHANGE_SINCE)"

# The same string, one line, no keys: `cat /opt/yantrik/.version` is what a person types, and
# `.version` existed before BUILD did so scripts and habits still point at it.
#
# It used to be written only by the ISO builder, from that script's own idea of the version, and
# by nothing afterwards — so a machine held `.version` = 0.3.0 (a literal that sat in the ISO
# script for five months) beside `BUILD` = version=v0.1.0-179-g6fc8b13, and answered whichever
# one you happened to ask. Both files come off this one variable now; the ISO build takes its
# copy out of the marker, and `yantrik-update` rewrites both on every apply and rollback.
printf '%s\n' "$VERSION" > "$ROOT/.version"

mkdir -p "$OUT_DIR"
TARBALL="$OUT_DIR/${NAME}.tar.zst"
say "Packing"
if command -v zstd >/dev/null 2>&1; then
  tar --zstd -cf "$TARBALL" -C "$STAGE" "$NAME"
else
  TARBALL="$OUT_DIR/${NAME}.tar.gz"
  tar -czf "$TARBALL" -C "$STAGE" "$NAME"
  echo "   zstd not installed — wrote gzip instead"
fi

# A checksum beside the artifact, because "did the download finish" and "is this the build
# I think it is" are the two questions every install path ends up asking.
( cd "$OUT_DIR" && sha256sum "$(basename "$TARBALL")" > "$(basename "$TARBALL").sha256" )

# Stable names, so cloud-init and the ISO can point at one URL forever.
case "$TARBALL" in *.tar.zst) LEXT=tar.zst ;; *.tar.gz) LEXT=tar.gz ;; *) LEXT="${TARBALL##*.}" ;; esac
ln -sf "$(basename "$TARBALL")" "$OUT_DIR/yantrik-os-linux-amd64.$LEXT" 2>/dev/null || true

say "Built"
echo "   $TARBALL"
echo "   $(du -h "$TARBALL" | cut -f1)  ·  $(cut -d= -f2 <<<"$(grep binaries "$ROOT/BUILD")") binaries  ·  $GITREV"

# ── Publishing ─────────────────────────────────────────────────────────────────────────
#
# Only runs with --publish CHANNEL. Kept in this script rather than a separate one because
# the artifact and its checksum are produced here, and a publisher that recomputes either
# can disagree with what was built — which is the kind of difference nobody notices until
# a machine installs something other than what was tested.
if [ -n "${PUBLISH_CHANNEL:-}" ]; then
  RELEASES_IP="${RELEASES_IP:-192.168.4.28}"
  SSH_KEY="${SSH_KEY:-$HOME/.ssh/id_deploy}"
  # IdentitiesOnly=yes so ssh offers this key and only this key. Without it, ssh tries every
  # key the agent holds first and the server can refuse the connection before the right one is
  # reached — the exact failure that made a homelab host look unreachable earlier in this work.
  SSH_OPTS="-o StrictHostKeyChecking=no -o IdentitiesOnly=yes -o BatchMode=yes -i $SSH_KEY"
  REMOTE="/var/www/releases/$PUBLISH_CHANNEL"

  say "Publishing to $PUBLISH_CHANNEL"
  BASE="$(basename "$TARBALL")"
  # `${BASE##*.}` strips only the LAST extension, so a .tar.zst published as .zst — a name
  # nothing asks for. The verification below passed anyway, because it checked the name it
  # had just written rather than the one a consumer uses.
  case "$BASE" in
    *.tar.zst) EXT="tar.zst" ;;
    *.tar.gz)  EXT="tar.gz" ;;
    *)         EXT="${BASE##*.}" ;;
  esac

  ssh $SSH_OPTS "root@$RELEASES_IP" "mkdir -p $REMOTE" || fail "cannot reach $RELEASES_IP"

  # Upload under the dated name first, then move the -latest pointer. A reader that catches
  # the window sees the old build rather than a half-written one.
  scp $SSH_OPTS "$TARBALL" "$TARBALL.sha256" "root@$RELEASES_IP:$REMOTE/" \
    || fail "upload failed"
  ssh $SSH_OPTS "root@$RELEASES_IP" \
    "cd $REMOTE && ln -sf '$BASE' 'yantrik-os-latest-linux-amd64.$EXT' && ln -sf '$BASE.sha256' 'yantrik-os-latest-linux-amd64.$EXT.sha256'" \
    || fail "could not update the latest pointer"

  # The signed manifest (#537), which is the one a current updater believes. It is signed
  # here, with a key from the environment, and stored beside the bundle; the unsigned manifest
  # below stays for the machines whose updater predates the signature and reads nothing else.
  # No key, no publish: this never leaves a release a signed updater would refuse.
  SIGN_KEY_ARGS=()
  if [ -n "${UPDATE_SIGNING_KEY_FILE:-}" ]; then
    SIGN_KEY_ARGS=(--key-file "$UPDATE_SIGNING_KEY_FILE")
  elif [ "$PUBLISH_CHANNEL" = nightly ] && [ -n "${UPDATE_SIGNING_KEY_NIGHTLY:-}" ]; then
    SIGN_KEY_ARGS=(--key-env UPDATE_SIGNING_KEY_NIGHTLY)
  else
    fail "no signing key for $PUBLISH_CHANNEL: set UPDATE_SIGNING_KEY_FILE to the key's path (nightly may use UPDATE_SIGNING_KEY_NIGHTLY). Nothing was published unsigned."
  fi
  mkdir "$STAGE/voice"
  bash "$SCRIPT_DIR/voice-assets.sh" stage "$STAGE/voice"
  for file in "$STAGE"/voice/voice-*; do
    name="$(basename "$file")"
    ssh $SSH_OPTS "root@$RELEASES_IP" "cd '$REMOTE' && echo '${name#voice-}  $name' | sha256sum -c --status -" && continue
    scp $SSH_OPTS "$file" "root@$RELEASES_IP:$REMOTE/.$name.part" &&
      ssh $SSH_OPTS "root@$RELEASES_IP" "cd '$REMOTE' && echo '${name#voice-}  .$name.part' | sha256sum -c --status - && chmod 644 '.$name.part' && mv '.$name.part' '$name'" ||
      fail "voice upload"
  done
  SIGNED_MANIFEST="$(mktemp)"
  "$SCRIPT_DIR/sign-manifest.sh" --channel "$PUBLISH_CHANNEL" --version "$VERSION" --git "$GITREV" \
    --artifact "$BASE" --sha256 "$(cut -d' ' -f1 < "$TARBALL.sha256")" --binaries "${#BINS[@]}" \
    --voice-index "$SCRIPT_DIR/voice-models.list" "${SIGN_KEY_ARGS[@]}" --out "$SIGNED_MANIFEST" || { rm -f "$SIGNED_MANIFEST"; fail "could not sign the manifest"; }
  scp $SSH_OPTS "$SIGNED_MANIFEST" "root@$RELEASES_IP:$REMOTE/release.signed.new" \
    && ssh $SSH_OPTS "root@$RELEASES_IP" "mv '$REMOTE/release.signed.new' '$REMOTE/release.signed'" \
    || { rm -f "$SIGNED_MANIFEST"; fail "could not upload the signed manifest"; }
  rm -f "$SIGNED_MANIFEST"

  # The manifest is what a machine reads to answer "is there something newer than me".
  # Updated in place so the other channels keep whatever they were pointing at.
  ssh $SSH_OPTS "root@$RELEASES_IP" "python3 - <<'PYEOF'
import json, os
path = '/var/www/releases/manifest.json'
m = {'channels': {}}
if os.path.exists(path):
    try:
        m = json.load(open(path))
    except Exception:
        pass   # a corrupt manifest should not stop a good build being published
m.setdefault('channels', {})['$PUBLISH_CHANNEL'] = {
    'version': '$VERSION',
    'date': '$(date -u +%Y-%m-%d)',
    'url': '/$PUBLISH_CHANNEL',
    'notes': 'Build $GITREV ($(date -u +%Y-%m-%d))',
    'git': '$GITREV',
    'artifact': '$BASE',
    'sha256': '$(cut -d" " -f1 < "$TARBALL.sha256")',
    'binaries': ${#BINS[@]},
}
json.dump(m, open(path, 'w'), indent=2)
print('  manifest: $PUBLISH_CHANNEL -> $VERSION')
PYEOF" || fail "manifest update failed"

  # Verify by fetching, not by trusting the upload. The checksum is the whole point of
  # publishing one: a 200 with the wrong bytes reads exactly like a 200 with the right ones.
  say "Verifying what is actually being served"
  #
  # Fetch the channel THIS RUN published to. That sounds obvious; it was not what happened.
  #
  # This used to read the URL out of cloud-init/user-data.yaml, on the reasoning that a
  # publisher and an installer which each derive the name separately will drift apart. The
  # reasoning is right and the implementation was wrong: that file names one specific channel
  # (nightly), so publishing to any other channel downloaded nightly's bundle and compared it
  # against the bundle we had just built somewhere else. A correct publish to `stable` failed
  # verification with a hash that, read against the manifest, turned out to be nightly's.
  #
  # So the URL comes from the channel, and cloud-init is used for what it can actually
  # settle — the host — with a warning rather than a failure if it points somewhere else.
  CI_URL="$(grep -o 'http[^"]*yantrik-os-latest[^"]*' "$SCRIPT_DIR/cloud-init/user-data.yaml" 2>/dev/null | head -1)"
  # And from the machine this run uploaded to, not from whatever the release name resolves to.
  # releases.yantrikos.com moved to the public host, while this script publishes to the LAN box
  # at $RELEASES_IP (the test stage): every LAN publish on 2026-09-27 "failed" verification
  # against the public server's bytes while the LAN box served exactly the right ones.
  URL="http://$RELEASES_IP/$PUBLISH_CHANNEL/yantrik-os-latest-linux-amd64.$EXT"

  CI_CHANNEL="$(printf '%s' "$CI_URL" | sed -n 's#.*/\([^/]*\)/yantrik-os-latest.*#\1#p')"
  if [ -n "$CI_CHANNEL" ] && [ "$CI_CHANNEL" != "$PUBLISH_CHANNEL" ]; then
    printf '   note: a fresh install follows %s, and this build went to %s\n' \
      "$CI_CHANNEL" "$PUBLISH_CHANNEL"
  fi

  GOT="$(curl -sfL "$URL" | sha256sum | cut -d' ' -f1)" || fail "cannot fetch $URL"
  WANT="$(cut -d' ' -f1 < "$TARBALL.sha256")"
  if [ "$GOT" = "$WANT" ]; then
    echo "   $URL"
    echo "   sha256 matches the artifact that was built"
  else
    fail "served bytes do not match what was built (got $GOT, want $WANT)"
  fi

  # ── Retention ──
  #
  # A nightly channel with no retention is a disk filling at ~240 MB a build; five had
  # accumulated to 1.4 GB before anyone looked. Keep the newest RETAIN bundles and delete the
  # rest, AFTER the verification above — so a publish that turned out to serve the wrong bytes
  # has not already deleted the build that was working.
  #
  # Deliberately by modification time and never by name: the version string contains a date
  # that is the BUILD date, and a rebuild of an old commit would sort itself into the wrong
  # place. Whatever `-latest` points at is protected regardless of age.
  RETAIN="${RELEASE_RETAIN:-3}"
  say "Pruning $PUBLISH_CHANNEL to the newest $RETAIN"
  ssh $SSH_OPTS "root@$RELEASES_IP" "
    cd $REMOTE || exit 0
    KEEP=\$(readlink yantrik-os-latest-linux-amd64.$EXT 2>/dev/null)
    ls -1t *.tar.zst *.tar.gz 2>/dev/null | grep -v '^yantrik-os-latest' | tail -n +\$(($RETAIN + 1)) | while read -r old; do
      [ \"\$old\" = \"\$KEEP\" ] && continue
      rm -f -- \"\$old\" \"\$old.sha256\"
      echo \"   removed \$old\"
    done
    echo \"   \$(ls -1 *.tar.zst *.tar.gz 2>/dev/null | grep -v '^yantrik-os-latest' | wc -l) kept, \$(df -h . | awk 'NR==2{print \$4}') free\"
  " || echo "   (prune skipped)"
fi
