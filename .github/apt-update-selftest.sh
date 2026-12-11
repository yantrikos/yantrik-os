#!/usr/bin/env bash
# apt-update-selftest.sh: apt-update.sh lets a failed update through only when every failing
# line names a repository that is not Ubuntu's. A stand-in `sudo` replays apt's output.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/sudo" << 'EOF'
#!/usr/bin/env bash
cat "$FAKE_OUT"
exit "$FAKE_STATUS"
EOF
chmod +x "$tmp/sudo"

failed=0
# case <name> <apt exit status> <wanted helper status> <apt output, with \n>
case_() {
  local name=$1 status=$2 want=$3 got
  printf '%b' "$4" > "$tmp/out"
  FAKE_OUT="$tmp/out" FAKE_STATUS=$status PATH="$tmp:$PATH" bash "$here/apt-update.sh" > "$tmp/said" 2>&1
  got=$?
  if [ "$got" -eq "$want" ]; then
    echo "ok   $name"
  else
    echo "FAIL $name: exit $got, wanted $want"
    sed 's/^/     | /' "$tmp/said"
    failed=1
  fi
}

ubuntu_ok='Hit:1 http://azure.archive.ubuntu.com/ubuntu noble InRelease\n'
trailer='E: Some index files failed to download. They have been ignored, or old ones used instead.\n'

case_ "a clean update" 0 0 "$ubuntu_ok"
case_ "a third-party repository answers 503" 100 0 \
  "${ubuntu_ok}Err:2 https://packages.microsoft.com/repos/azure-cli noble InRelease\n  503  Service Unavailable\nE: Failed to fetch https://packages.microsoft.com/repos/azure-cli/dists/noble/InRelease  503\n$trailer"
case_ "a third-party repository is no longer signed" 100 0 \
  "${ubuntu_ok}E: The repository 'https://dl.google.com/linux/chrome/deb stable Release' is no longer signed.\nW: http://archive.ubuntu.com/ubuntu: a note that is not a failure\n"
case_ "Ubuntu's archive fails" 100 100 \
  "Err:1 http://azure.archive.ubuntu.com/ubuntu noble InRelease\n  Connection timed out\nE: Failed to fetch http://azure.archive.ubuntu.com/ubuntu/dists/noble/InRelease\n$trailer"
case_ "a third-party repository and Ubuntu's security archive both fail" 100 100 \
  "Err:2 https://packages.microsoft.com/x noble InRelease\nW: Failed to fetch http://security.ubuntu.com/ubuntu/dists/noble-security/InRelease\n$trailer"
case_ "Ubuntu's archive behind a port and a user name" 100 100 \
  "E: Failed to fetch https://user:secret@ESM.Ubuntu.com:443/infra/ubuntu/dists/noble/InRelease\n"
case_ "the package lists are locked" 100 100 \
  "E: Could not get lock /var/lib/apt/lists/lock. It is held by process 4242 (apt-get)\nE: Unable to lock directory /var/lib/apt/lists/\n"
case_ "a mirror list source fails and names no host" 100 100 \
  "Err:2 mirror+file:/etc/apt/apt-mirrors.txt noble InRelease\n  Mirror list is empty\n$trailer"
case_ "a failure that says nothing" 100 100 "Killed\n"
case_ "only apt's closing line" 100 100 "$trailer"
case_ "a host that only ends like Ubuntu's" 100 0 \
  "Err:3 https://notubuntu.com/repo stable InRelease\n$trailer"

[ "$failed" -eq 0 ] && echo "apt-update: all ok"
exit "$failed"
