#!/bin/sh
# Yantrik Mind, from Settings → Minds: mind.sh
#
# Nothing to fetch and nothing written: the Mind's account is set up by yantrik-update migrate-minds,
# which starts nothing unless the Mind is chosen (#1759). Starting is root's, so this asks the updater
# (harness start mind) and then checks the service is up and the Mind has attached, and records it as installed only then. The model goes over its memory socket's
# POST /provider, which is the model half's (#675), not this file's.
set -eu
. "$(dirname "$0")/common.sh"
HARNESS=mind

[ -x /opt/yantrik-mind/bin/yantrik-mind ] || fail "this image carries no Yantrik Mind in /opt/yantrik-mind"
if ! systemctl is-active --quiet yantrik-mind.service; then
    # The image carries the Mind but does not start it (#1759): choosing it is what does.
    say "starting Yantrik Mind"
    sudo -n /opt/yantrik/bin/yantrik-update harness start mind \
        || fail "Yantrik Mind would not start. If its account is not set up, run once in a terminal: sudo yantrik-update migrate-minds"
fi
say "Yantrik Mind is running under its own account"
prove mind 60
say "Yantrik Mind is installed and attached to this desktop"
