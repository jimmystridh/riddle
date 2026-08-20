#!/usr/bin/env bash
# Stage a target-specific AppLoad bundle.
# Usage: ./scripts/make-bundle.sh [ferrari|rm2]
set -euo pipefail
cd "$(dirname "$0")/.."

# shellcheck source=scripts/target.sh
source scripts/target.sh

if [ "$#" -gt 1 ]; then
    echo "usage: ./scripts/make-bundle.sh [ferrari|rm2]" >&2
    exit 2
fi

DEVICE=${1:-${RIDDLE_TARGET:-ferrari}}
riddle_resolve_target "$DEVICE"

SNAPSHOT_ROOT="$PWD/target/bundle-input/$RIDDLE_TARGET_DEVICE"
CURRENT="$SNAPSHOT_ROOT/current"
[ -f "$CURRENT" ] || { echo "build first: ./build-takeover.sh $DEVICE" >&2; exit 1; }
IFS= read -r SNAPSHOT_ID < "$CURRENT"
if [ "${#SNAPSHOT_ID}" -ne 64 ] || [[ "$SNAPSHOT_ID" == *[!0-9a-f]* ]]; then
    echo "invalid bundle-input pointer: $CURRENT" >&2
    exit 1
fi
SNAPSHOT="$SNAPSHOT_ROOT/$SNAPSHOT_ID"
[ -d "$SNAPSHOT" ] || { echo "missing bundle-input snapshot: $SNAPSHOT" >&2; exit 1; }
[ "$(riddle_sha256 "$SNAPSHOT/target-manifest.txt")" = "$SNAPSHOT_ID" ] || {
    echo "snapshot directory does not match its manifest hash: $SNAPSHOT" >&2
    exit 1
}
riddle_verify_snapshot "$SNAPSHOT"

for input in scripts/appload-launch.sh scripts/riddle-takeover.sh \
    external.manifest.json icon.png oracle.env.example settings.schema.json; do
    [ -f "$input" ] || { echo "missing bundle input: $input" >&2; exit 1; }
done

DIST_PARENT="$PWD/dist/$RIDDLE_TARGET_DEVICE"
DIST="$DIST_PARENT/riddle"
mkdir -p "$DIST_PARENT"
STAGING=$(mktemp -d "$DIST_PARENT/.riddle.XXXXXX")
OLD_DIST=
cleanup() {
    [ -z "$STAGING" ] || rm -rf "$STAGING"
    if [ -n "$OLD_DIST" ] && [ -d "$OLD_DIST" ]; then
        if [ -e "$DIST" ]; then
            rm -rf "$OLD_DIST"
        else
            mv "$OLD_DIST" "$DIST"
        fi
    fi
}
trap cleanup EXIT

install -m 755 "$SNAPSHOT/riddle-takeover" "$STAGING/riddle"
install -m 755 "$SNAPSHOT/libquill.so" "$SNAPSHOT/panel-supervisor" "$STAGING/"
install -m 755 "$SNAPSHOT/takeover.sh" "$SNAPSHOT/panel-recover.sh" "$STAGING/"
install -m 755 scripts/appload-launch.sh scripts/riddle-takeover.sh "$STAGING/"
install -m 644 "$SNAPSHOT/target-manifest.txt" "$STAGING/"
install -m 644 external.manifest.json icon.png oracle.env.example settings.schema.json "$STAGING/"

riddle_validate_target_elf "$STAGING/riddle"
riddle_validate_target_elf "$STAGING/libquill.so"
riddle_validate_target_elf "$STAGING/panel-supervisor"
riddle_validate_dynamic_contract \
    "$STAGING/riddle" "$STAGING/libquill.so" "$STAGING/panel-supervisor"

if [ -e "$DIST" ]; then
    OLD_DIST=$(mktemp -d "$DIST_PARENT/.riddle.previous.XXXXXX")
    rmdir "$OLD_DIST"
    mv "$DIST" "$OLD_DIST"
fi
mv "$STAGING" "$DIST"
STAGING=
if [ -n "$OLD_DIST" ]; then
    rm -rf "$OLD_DIST"
    OLD_DIST=
fi

echo "staged: $(du -sh "$DIST" | cut -f1) in $DIST/"
echo "publish with: remagic publish $DIST -catalog-dir <remagic checkout>"
