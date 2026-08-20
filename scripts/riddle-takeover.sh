#!/bin/sh
# Configure and launch the diary. A Remagic session already owns the panel;
# every other launch delegates panel ownership to Quill's native supervisor.
HERE=$(CDPATH='' cd -P "$(dirname "$0")" 2>/dev/null && pwd)
if [ -z "$HERE" ]; then
    echo "riddle-takeover: cannot resolve the bundle directory" >&2
    exit 127
fi
REMAGIC_OWNS_PANEL=${REMAGIC_SESSION:-}

# Oracle config: put your API key in oracle.env next to this script, e.g.
#   RIDDLE_OPENAI_KEY=sk-...
#   RIDDLE_OPENAI_BASE=https://api.openai.com/v1     # optional
#   RIDDLE_OPENAI_MODEL=gpt-4o-mini                  # optional
# Without it, riddle falls back to the pi backend (if pi is installed).
if [ -f "$HERE/oracle.env" ]; then
    set -a
    # shellcheck source=/dev/null
    . "$HERE/oracle.env"
    set +a
fi

if ! cd "$HERE"; then
    echo "riddle-takeover: cannot enter the bundle directory" >&2
    exit 127
fi

if [ -n "$REMAGIC_OWNS_PANEL" ]; then
    unset QUILL_PANEL_WAKE_TAG QUILL_PANEL_WAKE_LOCK QUILL_PANEL_WAKE_UNLOCK
    exec env \
        LD_LIBRARY_PATH="$HERE:/home/root/quill:/usr/lib/plugins/scenegraph${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
        PAPERTERM_SHELL= HOME=/home/root \
        "$HERE/riddle"
fi

exec env \
    QUILL_RUNTIME_DIR="$HERE" \
    PAPERTERM_SHELL= HOME=/home/root \
    "$HERE/takeover.sh" "$HERE/riddle"
