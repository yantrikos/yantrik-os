#!/usr/bin/env bash
# apt-update.sh: `sudo apt-get update` that tolerates a failing THIRD-PARTY repository and
# nothing else.
#
# A hosted runner's image carries repositories that are not Ubuntu's (Microsoft, Google, ...).
# On 11 Dec 2026 one of them failed and took every job down at this step, though nothing we
# install comes from it. So: when the update fails, it is let through only if every failing
# line names a host that is not Ubuntu's own archive. A failure of Ubuntu's archive, or a
# failure this script cannot attribute to a repository, stays fatal: going on with old or
# missing package lists installs the wrong thing or fails later with a worse message.
#
# The update's own output is printed whenever it fails, so the warning names the repository.
set -uo pipefail

out=$(sudo apt-get update 2>&1)
status=$?
[ "$status" -eq 0 ] && exit 0

printf '%s\n' "$out"
failing=$(printf '%s\n' "$out" | grep -E '^(Err:|E:|W: Failed to fetch)' || true)
if [ -z "$failing" ]; then
  echo "::error::apt-get update failed (exit $status) and named no repository; not going on"
  exit "$status"
fi
if printf '%s\n' "$failing" | grep -Eq '(^|[./ ])ubuntu\.com'; then
  echo "::error::apt-get update failed for Ubuntu's own archive (exit $status); not going on with old package lists"
  exit "$status"
fi
first=$(printf '%s\n' "$failing" | head -n 1)
echo "::warning::apt-get update: a third-party repository failed; going on, since Ubuntu's own archive was read. First failing line: $first"
exit 0
