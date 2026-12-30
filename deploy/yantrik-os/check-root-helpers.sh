#!/bin/bash
# check-root-helpers.sh — the release bundle carries every root helper an image installs (#1269).
#
# The first `yantrik-update apply` on an ISO install removed yantrik-broadcom-wifi and yantrik-mac-fans:
# the image installed them and the bundle did not carry them. root-helpers.list is the one list of
# what lives at the top level of /usr/lib/yantrik. This fails when
#   - the bundle step (bundle-root-helpers.sh, run here into a scratch folder) does not make
#     share/root-helpers hold exactly the list's `ship` names, each 0755 and identical to its source,
#     with share/root-helpers.list identical to the list;
#   - build-release.sh does not call that step, exactly, outside a comment; has any other line that
#     names share/root-helpers (a later rm, a call into another root); does not hash-list both the list
#     and root-helpers/* on its sha256sum line; or lost the guard that fails the build when a bundled
#     helper has no line in the root-files list (marked `# root-helpers:guard`);
#   - the list is malformed: an unknown kind, a name twice, a `ship` source that is missing, a `within`
#     line (a file an update puts inside a directory an image made, #2071) with a directory no `dir` line
#     makes, a source that is missing, a `..`, a `/` or a leading dot in a name, or one carried twice;
#     or the bundle puts such a file anywhere but share/root-helpers/.within/<dir>/<name>, hash-listed
#     (build-release.sh), where no glob over the helpers takes it for a top-level helper;
#   - yantrik-update's WITHIN_SHIPPED (the versions of a `within` file an update may replace, #2071) lacks
#       the sha256 of the tree's own file, which the next nightly's images carry and an updater without
#       it would leave for ever; or lacks a line that origin/main has (a version once shipped, dropped).
#       The second needs main: `git fetch origin main` in CI, or ROOT_HELPERS_MAIN_UPDATER naming a copy of
#       main's yantrik-update. When main's cannot be read the check fails, it does not pass;
#   - a script that builds an image puts something at the top level of /usr/lib/yantrik that the
#     list does not ship (a file it installs must be `ship`, not `retire` or `dir`): a literal name, a destination that ends at the directory (cp x dir/,
#     install -t dir), a variable standing for it, or /usr/lib/yantrik/$name. The one legitimate
#     case, the image copying the bundle's own share/root-helpers, carries the marker comment
#     `# root-helpers:bundle-copy` on its line.
#
#   check-root-helpers.sh [DIR]     DIR holds the scripts and the list (default: this directory)
set -u
DIR="${1:-$(cd "$(dirname "$0")" && pwd)}"
LIST="$DIR/root-helpers.list"
MARK='root-helpers:bundle-copy'
fails=0
bad() { echo "check-root-helpers: $*" >&2; fails=$((fails + 1)); }

[ -f "$LIST" ] || { echo "check-root-helpers: no $LIST" >&2; exit 1; }
entries="$(grep -v '^[[:space:]]*#' "$LIST" | awk 'NF')"
# A `within` line's own name is <dir>/<name>: its second field is a directory some `dir` line names.
names="$(printf '%s\n' "$entries" | awk '$1 == "within" { print $2 "/" $3; next } { print $2 }')"
dups="$(printf '%s\n' "$names" | sort | uniq -d)"
[ -z "$dups" ] || bad "named twice in root-helpers.list: $(echo "$dups" | tr '\n' ' ')"
dirs="$(printf '%s\n' "$entries" | awk '$1 == "dir" { print $2 }')"
while read -r kind name src wsrc _; do
  case "$kind" in
    ship)
      if [ "$name" = yantrik-speaking ]; then
        [ "$src" = @bin/yantrik-speaking ] || bad "the speaking worker must come from the compiled bundle"
      else
        [ -f "$DIR/$src" ] || bad "root-helpers.list ships $name from $src, which is not there"
      fi ;;
    within)
      # name is the directory, src the file's name, wsrc its source
      grep -qxF -- "$name" <<< "$dirs" || bad "root-helpers.list: within $name $src: no 'dir $name' line, and an update never makes a directory"
      for part in "$name" "$src"; do
        case "$part" in
          ''|.*|*/*) bad "root-helpers.list: within $name $src: '$part' is empty, starts with a dot or has a slash" ;;
        esac
      done
      [ -n "$wsrc" ] && [ -f "$DIR/$wsrc" ] || bad "root-helpers.list carries $name/$src from '${wsrc:-}', which is not there" ;;
    retire|dir) ;;
    *) bad "root-helpers.list: unknown kind '$kind' ($name)" ;;
  esac
done <<< "$entries"

# WITHIN_SHIPPED, one `<dir>/<name> <sha256>` per line of the assignment in yantrik-update's text.
within_shipped() { awk '/^WITHIN_SHIPPED="/ { f = 1; sub(/^WITHIN_SHIPPED="/, "") } f { e = ($0 ~ /"[[:space:]]*$/); sub(/"[[:space:]]*$/, ""); if ($0 ~ /[^[:space:]]/) print; if (e) exit }'; }
tree_shipped="$(within_shipped < "$DIR/yantrik-update" 2>/dev/null || true)"
while read -r kind name src wsrc _; do
  [ "$kind" = within ] && [ -f "$DIR/$wsrc" ] || continue
  grep -qxF -- "$name/$src $(sha256sum "$DIR/$wsrc" | cut -d' ' -f1)" <<< "$tree_shipped"     || bad "yantrik-update's WITHIN_SHIPPED lacks $name/$src $(sha256sum "$DIR/$wsrc" | cut -d' ' -f1) ($wsrc as it is in this tree): an update would leave this version where it finds it"
done <<< "$entries"
if main_updater="$( if [ -n "${ROOT_HELPERS_MAIN_UPDATER:-}" ]; then cat -- "$ROOT_HELPERS_MAIN_UPDATER"; else git -C "$DIR" show origin/main:deploy/yantrik-os/yantrik-update; fi 2>/dev/null )"; then
  while read -r line; do
    [ -n "$line" ] || continue
    grep -qxF -- "$line" <<< "$tree_shipped" || bad "yantrik-update's WITHIN_SHIPPED lost the line origin/main has: $line (a version stays in the list for ever)"
  done < <(within_shipped <<< "$main_updater")
else
  bad "could not read yantrik-update from origin/main, so a WITHIN_SHIPPED line dropped from it cannot be seen (in CI: git fetch origin main; elsewhere: ROOT_HELPERS_MAIN_UPDATER=<a copy of main's yantrik-update>)"
fi

# The bundle step, run: what it makes is held to the list. First, how build-release.sh uses it.
REL="$DIR/build-release.sh"
GUARD='root-helpers:guard'
rel_raw="$(grep -v '^[[:space:]]*#' "$REL" 2>/dev/null)"
# Exactly one line carries the marker, it is the guard loop, and only it is exempt from the checks below.
guard_lines="$(grep -F "$GUARD" <<< "$rel_raw" || true)"
# shellcheck disable=SC2016  # a pattern, not an expansion
{ [ "$(grep -c . <<< "$guard_lines")" = 1 ] && grep -qE '^for h in "\$ROOT/share/root-helpers/"\*; do grep -qE .*\|\| fail ' <<< "$guard_lines"; } \
  || bad "build-release.sh must have exactly one line marked '# $GUARD', the loop that fails the build when a bundled helper is not in the root-files list (for h in \"\$ROOT/share/root-helpers/\"*; do grep -qE … || fail …)"
rel_code="$(grep -vF "$GUARD" <<< "$rel_raw" | sed 's/[[:space:]]#.*//')"
# shellcheck disable=SC2016  # a pattern, not an expansion
grep -qE '^bash "\$SCRIPT_DIR/bundle-root-helpers\.sh" "\$ROOT" \|\| fail ' <<< "$rel_code" \
  || bad "build-release.sh does not call: bash \"\$SCRIPT_DIR/bundle-root-helpers.sh\" \"\$ROOT\" || fail … (a call in a comment, a different root, or one that does not run does not count)"
sumline="$(grep 'sha256sum' <<< "$rel_code" | grep -F 'root-helpers.list' || true)"
grep -qF 'sha256sum root-helpers/.within/*/*' <<< "$rel_code" \
  || bad "build-release.sh does not hash-list root-helpers/.within/*/*: every file the list carries within a directory would be refused by every machine"
grep -qF 'root-helpers/*' <<< "$sumline" \
  || bad "build-release.sh's sha256sum line does not name both root-helpers.list and root-helpers/*: every helper would be refused and removed by every machine"
others="$(grep -F 'root-helpers/' <<< "$rel_code" | grep -v 'sha256sum' || true)"
[ -z "$others" ] || bad "build-release.sh names share/root-helpers outside the bundle step: $(head -1 <<< "$others")"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
# Exercise the compiled input too. A release without it must fail packaging.
grep -Eq '^ship[[:space:]]+yantrik-speaking[[:space:]]+@bin/yantrik-speaking$' <<< "$entries" ||
  bad "the compiled speaking worker is missing from root-helpers.list"
if bash "$DIR/bundle-root-helpers.sh" "$scratch/missing" >/dev/null 2>&1; then
  bad "bundle accepted a missing speaking worker"
fi
mkdir -p "$scratch/bin"
install -m 0755 /bin/true "$scratch/bin/yantrik-speaking"
if [ -f "$DIR/bundle-root-helpers.sh" ] && bash "$DIR/bundle-root-helpers.sh" "$scratch" 2>"$scratch/err"; then
  want="$(printf '%s\n' "$entries" | awk '$1 == "ship" { print $2 }' | sort)"
  have="$(find "$scratch/share/root-helpers" -mindepth 1 -maxdepth 1 ! -name '.*' -printf "%f\n" 2>/dev/null | sort)"
  hidden="$(find "$scratch/share/root-helpers" -mindepth 1 -maxdepth 1 -name '.*' -printf "%f\n" 2>/dev/null | sort)"
  [ -z "$hidden" ] || [ "$hidden" = .within ] || bad "the bundle's share/root-helpers holds [$(echo "$hidden" | tr '\n' ' ')] besides the helpers: only .within is the list's"
  # What the bundle holds within a directory, exactly the list's lines.
  wwant="$(printf '%s\n' "$entries" | awk '$1 == "within" { print $2 "/" $3 }' | sort)"
  whave="$(cd "$scratch/share/root-helpers/.within" 2>/dev/null && find . -mindepth 1 -type f -printf '%P\n' | sort)"
  [ "$wwant" = "$whave" ] || bad "the bundle's share/root-helpers/.within holds [$(echo "$whave" | tr '\n' ' ')], the list carries [$(echo "$wwant" | tr '\n' ' ')]"
  [ "$want" = "$have" ] || bad "the bundle's share/root-helpers holds [$(echo "$have" | tr '\n' ' ')], the list ships [$(echo "$want" | tr '\n' ' ')]"
  while read -r kind name src wsrc _; do
    if [ "$kind" = within ]; then
      f="$scratch/share/root-helpers/.within/$name/$src"
      [ -f "$f" ] || continue
      [ "$(stat -c %a "$f")" = 755 ] || bad "bundle: $name/$src is mode $(stat -c %a "$f"), not 755"
      cmp -s "$f" "$DIR/$wsrc" || bad "bundle: $name/$src is not identical to $wsrc"
      continue
    fi
    [ "$kind" = ship ] || continue
    f="$scratch/share/root-helpers/$name"
    [ -f "$f" ] || continue
    [ "$(stat -c %a "$f")" = 755 ] || bad "bundle: $name is mode $(stat -c %a "$f"), not 755"
    source="$DIR/$src"
    if [ "$name" = yantrik-speaking ]; then source="$scratch/bin/yantrik-speaking"; fi
    cmp -s "$f" "$source" || bad "bundle: $name is not identical to $src"
  done <<< "$entries"
  cmp -s "$scratch/share/root-helpers.list" "$LIST" || bad "bundle: share/root-helpers.list is not the list"
else
  bad "bundle-root-helpers.sh failed or is missing: $(cat "$scratch/err" 2>/dev/null)"
fi

# Everything that builds an image: the two image builds, both installers and what they stage.
scripts=("$DIR"/build-debian-iso.sh "$DIR"/build-image.sh "$DIR"/build-iso.sh "$DIR"/legacy/build-vbox-image.sh \
         "$DIR"/yantrik-install.sh "$DIR"/stage-*.sh "$DIR"/cloud-init/user-data.yaml)
for f in "${scripts[@]}"; do
  [ -f "$f" ] || continue
  code="$(grep -v '^[[:space:]]*#' "$f" | grep -vF "$MARK")"
  while IFS= read -r line; do
    # A line that makes a directory or names one in a variable is not installing a file in it.
    dirline=0; grep -qE 'install -d |install -[a-z]*d[a-z]* |mkdir |^[[:space:]]*[A-Za-z_]+=' <<< "$line" && dirline=1
    while read -r m; do
      [ -n "$m" ] || continue
      name="${m#usr/lib/yantrik/}"; slash=0
      case "$name" in */) slash=1; name="${name%/}" ;; esac
      kind="$(awk -v n="$name" '$2 == n { print $1; exit }' <<< "$entries")"
      if [ -z "$kind" ]; then
        bad "$(basename "$f") installs /usr/lib/yantrik/$name, which root-helpers.list does not name — the first update would not keep it (add it as ship)"
      elif [ "$kind" = retire ] || { [ "$kind" = dir ] && [ "$slash" = 0 ] && [ "$dirline" = 0 ]; }; then
        bad "$(basename "$f") installs /usr/lib/yantrik/$name as a file, and root-helpers.list says '$kind': a file an image installs must be 'ship', or the update removes it (or the bundle drops it)"
      fi
    done < <(grep -oE 'usr/lib/yantrik/[A-Za-z0-9][A-Za-z0-9._-]*/?' <<< "$line")
  done < <(grep 'usr/lib/yantrik/' <<< "$code")
  # Forms that put a file at the top level without a literal name.
  hits="$(grep -nE 'usr/lib/yantrik/\$|usr/lib/yantrik/["'\'']?([[:space:]]|$)|-t[ =]*["'\'']?[^ ]*usr/lib/yantrik["'\'']?|usr/lib/yantrik["'\'']?([[:space:]]*\\?$|[[:space:]]*([0-9]?[<>]|[;&|)]))' <<< "$code" || true)"
  # `install -d` and mkdir make the directory, not a helper in it; naming it in a variable does not.
  hits="$(grep -vE 'install -d |install -[a-z]*d[a-z]* |mkdir ' <<< "$hits" | grep . || true)"
  [ -z "$hits" ] || bad "$(basename "$f") puts files in /usr/lib/yantrik without naming them: $(head -1 <<< "$hits") — name them in root-helpers.list, or mark the bundle copy with '# $MARK'"
done

[ "$fails" = 0 ] && echo "check-root-helpers: the bundle carries every helper an image installs (root-helpers.list)"
[ "$fails" = 0 ]
