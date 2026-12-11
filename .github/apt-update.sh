#!/usr/bin/env bash
# apt-update.sh: `sudo apt-get update` that tolerates a failing THIRD-PARTY repository and
# nothing else.
#
# A hosted runner's image carries repositories that are not Ubuntu's (Microsoft, Google, ...).
# On 11 Dec 2026 one of them failed and took every job down at this step, though nothing we
# install comes from it.
#
# The rule names what is safe, not what is dangerous. A failed update is let through only when
#   - it has at least one failing line (`Err:`, `E:`, `W: Failed to fetch`), and
#   - every failing line carries an http(s) URL, and
#   - no such URL's host is ubuntu.com or a subdomain of it.
# apt's closing line "E: Some index files failed to download..." names nothing and is skipped.
# Everything else is fatal: Ubuntu's own archive failing, a failing line with no URL (a lock,
# dpkg, a `mirror+file:` source), or a failure with no failing line at all. Going on with old or
# missing package lists installs the wrong thing or fails later with a worse message.
#
# The update's own output is printed whenever it fails, so the warning names the repository.
set -uo pipefail

out=$(sudo env LC_ALL=C apt-get update 2>&1)
status=$?
[ "$status" -eq 0 ] && exit 0
printf '%s\n' "$out"

stop() {
  echo "::error::apt-get update failed (exit $status): $1; not going on with old package lists"
  exit "$status"
}

seen=0
first=""
while IFS= read -r line; do
  case "$line" in
    "E: Some index files failed to download"*) continue ;;
    Err:* | E:* | "W: Failed to fetch"*) ;;
    *) continue ;;
  esac
  seen=$((seen + 1))
  [ -n "$first" ] || first=$line
  if [[ "$line" =~ https?://([^/\'\"[:space:]]+) ]]; then
    host=${BASH_REMATCH[1],,}
    host=${host##*@} # user:password@host
    host=${host%%:*} # host:port
    case "$host" in
      ubuntu.com | *.ubuntu.com) stop "Ubuntu's own archive failed ($host)" ;;
    esac
  else
    stop "a failing line names no repository ($line)"
  fi
done <<< "$out"

[ "$seen" -gt 0 ] || stop "no failing line names a repository"
echo "::warning::apt-get update: only third-party repositories failed ($seen failing lines); going on, since Ubuntu's own archive was read. First: $first"
exit 0
