#!/usr/bin/env bash

# Canonical takeover target metadata and bundle-input validation.
# shellcheck disable=SC2034

riddle_resolve_target() {
    local device=$1

    case "$device" in
        ferrari)
            RIDDLE_TARGET_DEVICE=ferrari
            RIDDLE_RUST_TARGET=aarch64-unknown-linux-gnu
            RIDDLE_DEFAULT_SDK="$HOME/rm-sdk-3.26"
            RIDDLE_EXPECTED_OE_ARCH=aarch64
            RIDDLE_CARGO_LINKER_ENV=CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER
            RIDDLE_TARGET_CC_ENV=CC_aarch64_unknown_linux_gnu
            RIDDLE_EXPECTED_FILE_CLASS="ELF 64-bit"
            RIDDLE_ELF_CLASS=2
            RIDDLE_ELF_MACHINE=183
            RIDDLE_ARM_HARD_FLOAT=0
            ;;
        rm2)
            RIDDLE_TARGET_DEVICE=rm2
            RIDDLE_RUST_TARGET=armv7-unknown-linux-gnueabihf
            RIDDLE_DEFAULT_SDK="$HOME/rm-sdk-3.27-rm2"
            RIDDLE_EXPECTED_OE_ARCH=arm
            RIDDLE_CARGO_LINKER_ENV=CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER
            RIDDLE_TARGET_CC_ENV=CC_armv7_unknown_linux_gnueabihf
            RIDDLE_EXPECTED_FILE_CLASS="ELF 32-bit"
            RIDDLE_ELF_CLASS=1
            RIDDLE_ELF_MACHINE=40
            RIDDLE_ARM_HARD_FLOAT=1
            ;;
        *)
            echo "unsupported target: $device (expected ferrari or rm2)" >&2
            return 2
            ;;
    esac
}

riddle_sha256() {
    local path=$1

    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$path" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$path" | awk '{print $1}'
    else
        echo "neither sha256sum nor shasum is available" >&2
        return 1
    fi
}

riddle_elf_byte() {
    local path=$1
    local offset=$2
    local value

    value=$(LC_ALL=C od -An -t u1 -j "$offset" -N1 "$path") || return 1
    value=${value//[[:space:]]/}
    case "$value" in
        ''|*[!0-9]*) return 1 ;;
    esac
    printf '%s\n' "$value"
}

riddle_validate_target_elf() {
    local artifact=$1
    local description magic elf_class byte_order machine_low machine_high machine
    local flags_offset flag0 flag1 flag2 flag3 flags

    if [ ! -f "$artifact" ]; then
        echo "missing ELF artifact: $artifact" >&2
        return 1
    fi

    description=$(LC_ALL=C file "$artifact") || return 1
    case "$description" in
        *"$RIDDLE_EXPECTED_FILE_CLASS"*ARM*) ;;
        *)
            echo "$artifact does not match $RIDDLE_TARGET_DEVICE: $description" >&2
            return 1
            ;;
    esac

    magic=$(LC_ALL=C od -An -t x1 -N4 "$artifact") || return 1
    magic=${magic//[[:space:]]/}
    elf_class=$(riddle_elf_byte "$artifact" 4) || return 1
    byte_order=$(riddle_elf_byte "$artifact" 5) || return 1
    machine_low=$(riddle_elf_byte "$artifact" 18) || return 1
    machine_high=$(riddle_elf_byte "$artifact" 19) || return 1
    machine=$((machine_low | (machine_high << 8)))

    if [ "$magic" != 7f454c46 ] || [ "$byte_order" -ne 1 ] ||
        [ "$elf_class" -ne "$RIDDLE_ELF_CLASS" ] ||
        [ "$machine" -ne "$RIDDLE_ELF_MACHINE" ]; then
        echo "$artifact has the wrong ELF header for $RIDDLE_TARGET_DEVICE" >&2
        return 1
    fi

    if [ "$RIDDLE_ARM_HARD_FLOAT" -eq 1 ]; then
        flags_offset=36
        flag0=$(riddle_elf_byte "$artifact" "$flags_offset") || return 1
        flag1=$(riddle_elf_byte "$artifact" $((flags_offset + 1))) || return 1
        flag2=$(riddle_elf_byte "$artifact" $((flags_offset + 2))) || return 1
        flag3=$(riddle_elf_byte "$artifact" $((flags_offset + 3))) || return 1
        flags=$((flag0 | (flag1 << 8) | (flag2 << 16) | (flag3 << 24)))
        if (( (flags & 0x400) == 0 )); then
            echo "$artifact is ARM but does not declare the hard-float ABI" >&2
            return 1
        fi
    fi
}

riddle_objdump_headers() {
    local artifact=$1
    local tool=${RIDDLE_OBJDUMP:-objdump}

    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "objdump is required to validate ELF dynamic dependencies" >&2
        return 1
    fi
    LC_ALL=C "$tool" -p "$artifact"
}

riddle_validate_needed_paths() {
    local artifact=$1
    local headers needed

    if ! headers=$(riddle_objdump_headers "$artifact"); then
        echo "cannot inspect dynamic dependencies in $artifact" >&2
        return 1
    fi
    while IFS= read -r needed; do
        [ -n "$needed" ] || continue
        case "$needed" in
            */*)
                echo "$artifact has a non-portable DT_NEEDED entry: $needed" >&2
                return 1
                ;;
        esac
    done < <(printf '%s\n' "$headers" | awk '$1 == "NEEDED" { print $2 }')
}

riddle_validate_quill_exports() {
    local quill=$1
    local tool=${RIDDLE_NM:-nm}
    local raw_exports exports symbol

    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "nm is required to validate the libquill ABI" >&2
        return 1
    fi
    if ! raw_exports=$(LC_ALL=C "$tool" -D --defined-only "$quill" 2>/dev/null); then
        echo "cannot inspect exported symbols in $quill" >&2
        return 1
    fi
    exports=$(printf '%s\n' "$raw_exports" | awk 'NF { print $NF }')

    for symbol in \
        quill_abi_version \
        quill_surface_size \
        quill_init \
        quill_get_surface \
        quill_swap \
        quill_swap_ex \
        quill_swap_mono_fast \
        quill_swap_mono_quality \
        quill_swap_color \
        quill_swap_color_full \
        quill_process_events
    do
        if ! printf '%s\n' "$exports" | awk -v symbol="$symbol" '$0 == symbol { found = 1 } END { exit !found }'; then
            echo "$quill does not export required ABI symbol $symbol" >&2
            return 1
        fi
    done
}

riddle_validate_dynamic_contract() {
    local riddle=$1
    local quill=$2
    local supervisor=$3
    local riddle_headers quill_headers search_path soname

    riddle_validate_needed_paths "$riddle" || return 1
    riddle_validate_needed_paths "$quill" || return 1
    riddle_validate_needed_paths "$supervisor" || return 1

    riddle_headers=$(riddle_objdump_headers "$riddle") || return 1
    quill_headers=$(riddle_objdump_headers "$quill") || return 1

    if ! printf '%s\n' "$riddle_headers" |
        awk '$1 == "NEEDED" && $2 == "libquill.so" { found = 1 } END { exit !found }'; then
        echo "$riddle does not declare DT_NEEDED libquill.so" >&2
        return 1
    fi

    search_path=$(printf '%s\n' "$riddle_headers" |
        awk '$1 == "RUNPATH" || $1 == "RPATH" { print $2; exit }')
    case ":$search_path:" in
        *":\$ORIGIN:"*|*":\$ORIGIN/"*) ;;
        *)
            echo "$riddle does not search its bundle directory for libquill.so" >&2
            return 1
            ;;
    esac

    soname=$(printf '%s\n' "$quill_headers" | awk '$1 == "SONAME" { print $2; exit }')
    if [ "$soname" != libquill.so ]; then
        echo "$quill has SONAME '${soname:-missing}', expected libquill.so" >&2
        return 1
    fi
    if ! printf '%s\n' "$quill_headers" |
        awk '$1 == "NEEDED" && $2 == "libqsgepaper.so" { found = 1 } END { exit !found }'; then
        echo "$quill does not declare DT_NEEDED libqsgepaper.so" >&2
        return 1
    fi
    riddle_validate_quill_exports "$quill"
}

riddle_manifest_value() {
    local manifest=$1
    local key=$2

    awk -v key="$key" '
        index($0, key "=") == 1 {
            value = substr($0, length(key) + 2)
            count++
        }
        END {
            if (count == 1) print value
            else exit 1
        }
    ' "$manifest"
}

riddle_manifest_expect() {
    local manifest=$1
    local key=$2
    local expected=$3
    local actual

    if ! actual=$(riddle_manifest_value "$manifest" "$key"); then
        echo "$manifest is missing one unambiguous '$key' entry" >&2
        return 1
    fi
    if [ "$actual" != "$expected" ]; then
        echo "$manifest has $key=$actual, expected $expected" >&2
        return 1
    fi
}

riddle_verify_snapshot() {
    local snapshot=$1
    local manifest="$snapshot/target-manifest.txt"
    local name key expected actual

    [ -f "$manifest" ] || { echo "missing snapshot manifest: $manifest" >&2; return 1; }
    riddle_manifest_expect "$manifest" manifest_version 1 || return 1
    riddle_manifest_expect "$manifest" device "$RIDDLE_TARGET_DEVICE" || return 1
    riddle_manifest_expect "$manifest" rust_target "$RIDDLE_RUST_TARGET" || return 1
    riddle_manifest_expect "$manifest" elf_class "$RIDDLE_ELF_CLASS" || return 1
    riddle_manifest_expect "$manifest" elf_machine "$RIDDLE_ELF_MACHINE" || return 1
    riddle_manifest_expect "$manifest" arm_hard_float "$RIDDLE_ARM_HARD_FLOAT" || return 1
    riddle_manifest_expect "$manifest" quill_soname libquill.so || return 1

    for name in riddle-takeover libquill.so panel-supervisor takeover.sh panel-recover.sh; do
        [ -f "$snapshot/$name" ] || { echo "snapshot is missing $name" >&2; return 1; }
        key=${name//[-.]/_}_sha256
        if ! expected=$(riddle_manifest_value "$manifest" "$key"); then
            echo "$manifest is missing one unambiguous '$key' entry" >&2
            return 1
        fi
        actual=$(riddle_sha256 "$snapshot/$name") || return 1
        if [ "$actual" != "$expected" ]; then
            echo "$snapshot/$name does not match its manifest hash" >&2
            return 1
        fi
    done

    [ -x "$snapshot/riddle-takeover" ] || { echo "snapshot riddle is not executable" >&2; return 1; }
    [ -x "$snapshot/panel-supervisor" ] || { echo "snapshot supervisor is not executable" >&2; return 1; }
    [ -x "$snapshot/takeover.sh" ] || { echo "snapshot takeover.sh is not executable" >&2; return 1; }
    [ -x "$snapshot/panel-recover.sh" ] || { echo "snapshot panel-recover.sh is not executable" >&2; return 1; }

    riddle_validate_target_elf "$snapshot/riddle-takeover" || return 1
    riddle_validate_target_elf "$snapshot/libquill.so" || return 1
    riddle_validate_target_elf "$snapshot/panel-supervisor" || return 1
    riddle_validate_dynamic_contract \
        "$snapshot/riddle-takeover" \
        "$snapshot/libquill.so" \
        "$snapshot/panel-supervisor"
}
