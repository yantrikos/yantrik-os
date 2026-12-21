#!/bin/bash
# What ci.yml's `test` job runs on the throwaway VM (deploy/ci-runner/): check the baked-in
# compiler, then build and test the workspace in the two memory phases below. It runs on the VM
# as the job, after the VM's job-started hook (guest/yantrik-ci-job-started.sh) has admitted the
# job; it is not a boundary, and the branch it comes from may edit it like any file in the job.
#
# The VM has the toolchain, the native libraries and bubblewrap baked in, root-owned, and the
# workshops root made. It is fresh for this one job, so there is no lock to take, no shared
# target dir and no temp dir to clean. The compiler is checked rather than trusted: a branch
# may edit rust-toolchain.toml.
set -euo pipefail
cd "$(dirname "$0")/../.."

rustc --version | grep -q '^rustc 1.92.0 '

# Downloads first, on their own, with a limit (#1680). The VM's registry is empty at the start of every
# job, and on this network path a transfer sometimes stops with nothing received. Inside the build cargo
# then waits five minutes a batch and tries again, with no end but the job's own 150 minutes (21 Dec: 40
# minutes of downloads, and a run with no failing test was cancelled at the limit). Here a try that has
# not finished in five minutes is stopped and started again on new connections; what it had downloaded
# is kept, so each try gets further. One request a connection (no HTTP/2 multiplexing), so a connection
# that stalls holds one crate and not a batch. This is a way round, not the cause: #1680 stays open.
# The builds below are not made offline: what a fetch missed they download as before.
fetched=0
for try in 1 2 3 4; do
  if CARGO_HTTP_MULTIPLEXING=false CARGO_NET_RETRY=5 timeout 300 cargo fetch --locked; then
    fetched=1
    break
  fi
  echo "run-test-job: downloading the crates did not finish (try $try of 4)" >&2
done
if [ "$fetched" != 1 ]; then
  echo "::error::the crates could not be downloaded in four tries of five minutes (#1680): the network, not the code"
  exit 1
fi

# (the OOM priority is set by the controller on the VM's QEMU process on the node, not inside the guest)
# Memory, measured on the node (gate 5, 18 Nov; the serial console of the VM, which has 24 GB and no
# swap, and shares a node that cannot give it more): one rustc of the generated UI crate holds about 15.7 GB resident, and it is compiled twice, as
# the library and as the library's test harness; any other rustc held about 3.5 GB. At -j 24 and at
# -j 8 two of the big ones ran together beside the rest and the kernel killed one, which ended the runner.
# So two phases, and the big compile never overlaps anything:
#   1. everything except the UI crate and the one crate that depends on it, at -j 4:
#      4 x 3.5 GB = 14 GB, plus the OS, the runner and its 2 GB tmpfs: under 20 GB;
#   2. the rest (the UI crate's two units and its dependent) one job at a time: about 16 GB at most, so the job as a whole stays under 22 GB.
# Both use the configuration the tests use (the Build step in .github/actions/hosted-setup/action.yml says why), so the test
# step finds everything built. Tests run at -j 4 as well.
cargo build --workspace --exclude yantrik-ui --exclude yantrik-ui-slint --locked --lib --bins --tests --examples -j 4
cargo build --workspace --locked --lib --bins --tests --examples -j 1
cargo test --workspace --locked -j 4 --no-fail-fast
