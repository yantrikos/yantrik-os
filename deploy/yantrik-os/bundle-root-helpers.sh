#!/bin/bash
# bundle-root-helpers.sh — put the root helpers into a release bundle, from root-helpers.list (#1269).
#
#   bundle-root-helpers.sh ROOT     ROOT is the bundle's root: share/root-helpers/<name> for every
#                                   `ship` line, share/root-helpers/.within/<dir>/<name> for every
#                                   `within` line (a hidden name: no glob over the helpers, in this
#                                   updater or an older one, takes it for a top-level helper), and
#                                   share/root-helpers.list, a copy of the list.
#
# Called by build-release.sh, and by check-root-helpers.sh (CI) into a scratch folder, which holds
# the result against the list: a bundle that stops carrying a helper an image installs is removed
# from the machine's trust, and the cloud image never gets it.
set -eu
ROOT="${1:?usage: bundle-root-helpers.sh ROOT}"
HERE="$(cd "$(dirname "$0")" && pwd)"
LIST="$HERE/root-helpers.list"
[ -f "$LIST" ] || { echo "bundle-root-helpers: no $LIST" >&2; exit 1; }
mkdir -p "$ROOT/share/root-helpers"
while read -r kind a b c _; do
  case "$kind" in
    ship)    # ship <name> <source>
      source="$HERE/$b"
      if [ "$a:$b" = "yantrik-speaking:@bin/yantrik-speaking" ]; then
        source="$ROOT/bin/yantrik-speaking"
        [ -x "$source" ] && [ ! -L "$source" ] || {
          echo "bundle-root-helpers: missing compiled speaking worker (#2167)" >&2; exit 1
        }
      fi
      [ -f "$source" ] || { echo "bundle-root-helpers: root-helpers.list ships $a from $b, which is not there" >&2; exit 1; }
      install -m 0755 "$source" "$ROOT/share/root-helpers/$a" ;;
    within)  # within <dir> <name> <source>
      [ -f "$HERE/$c" ] || { echo "bundle-root-helpers: root-helpers.list carries $a/$b from $c, which is not there" >&2; exit 1; }
      install -d -m 0755 "$ROOT/share/root-helpers/.within/$a"
      install -m 0755 "$HERE/$c" "$ROOT/share/root-helpers/.within/$a/$b" ;;
  esac
done < <(grep -v '^[[:space:]]*#' "$LIST")
install -m 0644 "$LIST" "$ROOT/share/root-helpers.list"
