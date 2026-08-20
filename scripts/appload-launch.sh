#!/bin/sh
# AppLoad entry point for takeover mode. A standalone AppLoad launch starts
# inside xochitl's world, so detach it into a PID-1-owned transient unit before
# the native supervisor stops xochitl. Remagic sessions stay in the foreground.
#
# Works wherever the bundle is installed: we resolve our own directory rather
# than hardcoding a path, so dropping this folder into AppLoad just works.
HERE=$(CDPATH='' cd -P "$(dirname "$0")" 2>/dev/null && pwd)
if [ -z "$HERE" ]; then
    echo "appload-launch: cannot resolve the bundle directory" >&2
    exit 127
fi

# Remagic Home already owns xochitl's lifecycle and waits for the application.
# Do not detach or create a second panel owner inside that session.
if [ -n "${REMAGIC_SESSION:-}" ]; then
    exec "$HERE/riddle-takeover.sh"
fi

systemctl is-active --quiet riddle-takeover && exit 0

# The native supervisor is the only standalone panel owner. KillMode=mixed
# gives it the first TERM so it can stop the app group and restore the recorded
# xochitl state. An uncatchable supervisor failure deliberately leaves durable
# recovery state; panel-recover.sh validates that state before changing xochitl.
systemctl reset-failed riddle-takeover >/dev/null 2>&1 || :
exec systemd-run --unit=riddle-takeover --collect \
    --property="KillMode=mixed" \
    --property="TimeoutStopSec=20s" \
    "$HERE/riddle-takeover.sh"
