#!/bin/bash
# Build riddle in takeover mode for a reMarkable Paper Pro or reMarkable 2.
# Usage: ./build-takeover.sh [ferrari|rm2] [safe cargo execution arguments]
set -euo pipefail
cd "$(dirname "$0")"

# shellcheck source=scripts/target.sh
source scripts/target.sh

DEVICE=${RIDDLE_TARGET:-ferrari}
case "${1:-}" in
    ""|-*) ;;
    *)
        DEVICE=$1
        shift
        ;;
esac

riddle_resolve_target "$DEVICE"

CARGO_ARGS=()
while [ "$#" -gt 0 ]; do
    case "$1" in
        --locked|--offline|--frozen|--quiet|-q|--verbose|-v|-vv|--keep-going)
            CARGO_ARGS+=("$1")
            shift
            ;;
        --jobs|-j|--color|--message-format)
            if [ "$#" -lt 2 ]; then
                echo "$1 requires a value" >&2
                exit 2
            fi
            CARGO_ARGS+=("$1" "$2")
            shift 2
            ;;
        --jobs=*|-j[0-9]*|--color=*|--message-format=*)
            CARGO_ARGS+=("$1")
            shift
            ;;
        *)
            echo "unsupported cargo argument: $1" >&2
            echo "target, target-dir, profile, feature, and artifact selection are fixed by this build" >&2
            exit 2
            ;;
    esac
done

QUILL_DIR=${QUILL_DIR:-"$PWD/../quill"}
if [ ! -x "$QUILL_DIR/build.sh" ]; then
    echo "missing Quill checkout: $QUILL_DIR/build.sh" >&2
    exit 2
fi
QUILL_DIR=$(cd "$QUILL_DIR" && pwd)

SDK=${RIDDLE_SDK:-${QUILL_SDK:-$RIDDLE_DEFAULT_SDK}}
SDK_ENV=
for candidate in "$SDK"/environment-setup-*; do
    if [ -f "$candidate" ]; then
        SDK_ENV=$candidate
        break
    fi
done
if [ -z "$SDK_ENV" ]; then
    echo "no SDK environment found under $SDK" >&2
    exit 2
fi

# Quill uses one build directory for both architectures, so always rebuild the
# selected target before Cargo links it.
echo "building Quill for $DEVICE..."
QUILL_SDK="$SDK" "$QUILL_DIR/build.sh" "$DEVICE"

unset LD_LIBRARY_PATH
# shellcheck source=/dev/null
source "$SDK_ENV"
if [ "${OECORE_TARGET_ARCH:-}" != "$RIDDLE_EXPECTED_OE_ARCH" ]; then
    echo "SDK target architecture '${OECORE_TARGET_ARCH:-unknown}' does not match $DEVICE ($RIDDLE_EXPECTED_OE_ARCH)" >&2
    exit 2
fi

# The SDK's CC includes its CPU and sysroot flags as one string. Cargo and
# dependency build scripts need a single executable, so wrap that command.
LINKER_WRAPPER=$(mktemp "${TMPDIR:-/tmp}/riddle-sdk-cc.XXXXXX")
SNAPSHOT_TMP=
CURRENT_TMP=
cleanup() {
    [ -z "$LINKER_WRAPPER" ] || rm -f "$LINKER_WRAPPER"
    [ -z "$SNAPSHOT_TMP" ] || rm -rf "$SNAPSHOT_TMP"
    [ -z "$CURRENT_TMP" ] || rm -f "$CURRENT_TMP"
}
trap cleanup EXIT
cat > "$LINKER_WRAPPER" <<EOF
#!/bin/bash
exec $CC "\$@"
EOF
chmod +x "$LINKER_WRAPPER"

export "$RIDDLE_CARGO_LINKER_ENV=$LINKER_WRAPPER"
export "$RIDDLE_TARGET_CC_ENV=$LINKER_WRAPPER"
export QUILL_DIR

CARGO_TARGET_DIR="$PWD/target" cargo build "${CARGO_ARGS[@]}" \
    --release --target "$RIDDLE_RUST_TARGET" --features takeover

# The windowed (default-feature) build shares the same output path and would
# clobber this one. Copy the takeover binary to a distinct name so the two
# never collide.
OUT="$PWD/target/$RIDDLE_RUST_TARGET/release"
install -m 755 "$OUT/riddle" "$OUT/riddle-takeover"

QUILL_LIBRARY="$QUILL_DIR/build/libquill.so"
PANEL_SUPERVISOR="$QUILL_DIR/build/panel-supervisor"
QUILL_TAKEOVER="$QUILL_DIR/scripts/takeover.sh"
PANEL_RECOVER="$QUILL_DIR/scripts/panel-recover.sh"
for artifact in "$QUILL_LIBRARY" "$PANEL_SUPERVISOR" "$QUILL_TAKEOVER" "$PANEL_RECOVER"; do
    [ -f "$artifact" ] || { echo "missing Quill build artifact: $artifact" >&2; exit 1; }
done

SNAPSHOT_ROOT="$PWD/target/bundle-input/$RIDDLE_TARGET_DEVICE"
mkdir -p "$SNAPSHOT_ROOT"
SNAPSHOT_TMP=$(mktemp -d "$SNAPSHOT_ROOT/.snapshot.XXXXXX")
install -m 755 "$OUT/riddle-takeover" "$SNAPSHOT_TMP/"
install -m 755 "$QUILL_LIBRARY" "$PANEL_SUPERVISOR" "$SNAPSHOT_TMP/"
install -m 755 "$QUILL_TAKEOVER" "$PANEL_RECOVER" "$SNAPSHOT_TMP/"

RIDDLE_REVISION=$(git rev-parse HEAD 2>/dev/null || printf unknown)
QUILL_REVISION=$(git -C "$QUILL_DIR" rev-parse HEAD 2>/dev/null || printf unknown)
RIDDLE_DIRTY=0
QUILL_DIRTY=0
[ -z "$(git status --porcelain --untracked-files=normal 2>/dev/null)" ] || RIDDLE_DIRTY=1
[ -z "$(git -C "$QUILL_DIR" status --porcelain --untracked-files=normal 2>/dev/null)" ] || QUILL_DIRTY=1

{
    printf 'manifest_version=1\n'
    printf 'device=%s\n' "$RIDDLE_TARGET_DEVICE"
    printf 'rust_target=%s\n' "$RIDDLE_RUST_TARGET"
    printf 'elf_class=%s\n' "$RIDDLE_ELF_CLASS"
    printf 'elf_machine=%s\n' "$RIDDLE_ELF_MACHINE"
    printf 'arm_hard_float=%s\n' "$RIDDLE_ARM_HARD_FLOAT"
    printf 'quill_soname=libquill.so\n'
    printf 'riddle_revision=%s\n' "$RIDDLE_REVISION"
    printf 'riddle_dirty=%s\n' "$RIDDLE_DIRTY"
    printf 'quill_revision=%s\n' "$QUILL_REVISION"
    printf 'quill_dirty=%s\n' "$QUILL_DIRTY"
    for name in riddle-takeover libquill.so panel-supervisor takeover.sh panel-recover.sh; do
        key=${name//[-.]/_}_sha256
        printf '%s=%s\n' "$key" "$(riddle_sha256 "$SNAPSHOT_TMP/$name")"
    done
} > "$SNAPSHOT_TMP/target-manifest.txt"

riddle_verify_snapshot "$SNAPSHOT_TMP"
SNAPSHOT_ID=$(riddle_sha256 "$SNAPSHOT_TMP/target-manifest.txt")
SNAPSHOT_DIR="$SNAPSHOT_ROOT/$SNAPSHOT_ID"
if [ -d "$SNAPSHOT_DIR" ]; then
    riddle_verify_snapshot "$SNAPSHOT_DIR"
    rm -rf "$SNAPSHOT_TMP"
else
    chmod a-w "$SNAPSHOT_TMP"/* "$SNAPSHOT_TMP"
    mv "$SNAPSHOT_TMP" "$SNAPSHOT_DIR"
fi
SNAPSHOT_TMP=

CURRENT_TMP=$(mktemp "$SNAPSHOT_ROOT/.current.XXXXXX")
printf '%s\n' "$SNAPSHOT_ID" > "$CURRENT_TMP"
mv -f "$CURRENT_TMP" "$SNAPSHOT_ROOT/current"
CURRENT_TMP=

echo "built: $OUT/riddle-takeover ($DEVICE takeover; libquill-linked)"
echo "snapshot: $SNAPSHOT_DIR"
