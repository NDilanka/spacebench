#!/usr/bin/env sh
# SpaceBench gate (POSIX shell). Mirrors scripts/check.ps1 on Linux/macOS hosts.
#
# Usage, from any directory:
#   sh scripts/check.sh
#
# Gates:
#   1. physics       - cargo test --locked --workspace (core + dock conformance)
#   2. clippy        - native --all-targets and wasm32 --lib with -D warnings
#   3. determinism   - Step 1 ABI probe + 15 scripted native-vs-Wasm pairs
#   4. dock_parity   - Step 2 6-tier closed-loop native-vs-Wasm + bidirectional
#                      cross-target action-log replay across all 5 hashes
#   5. text_parity   - Step 3 text path: native vs Wasm over Ticks action text per tier,
#                      plus the Wasm text-error cases
#   6. certification - 180/180 public certification flights (6 tiers x 30 seeds)
#
# Every gate runs even when an earlier one fails. Exit code 1 if any gate fails.

set -u

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
ROOT_DIR=$(CDPATH='' cd -- "$SCRIPT_DIR/.." && pwd)
cd "$ROOT_DIR" || exit 1

echo "== tool versions"
for tool in rustc cargo node; do
    echo "> $tool --version"
    "$tool" --version 2>&1 | sed 's/^/  /'
done

TARGET_DIR=$(cargo metadata --no-deps --format-version 1 --locked 2>/dev/null \
    | node -e 'const fs=require("fs"); const m=JSON.parse(fs.readFileSync(0,"utf8")); console.log(m.target_directory || "");')

NATIVE_BIN="$TARGET_DIR/release/native_hash"
WASM_FILE="$TARGET_DIR/wasm32-unknown-unknown/release/spacebench_wasm.wasm"
NODE_SCRIPT="$ROOT_DIR/scripts/wasm_hash.mjs"

PASS_PHYSICS=0
PASS_CLIPPY=0
PASS_DETERMINISM=0
PASS_DOCK_PARITY=0
PASS_TEXT_PARITY=0
PASS_CERTIFICATION=0

echo ""
echo "== gate: physics"
if cargo test --locked --workspace; then
    PASS_PHYSICS=1
fi

echo ""
echo "== gate: clippy"
CLIPPY_NATIVE=0
CLIPPY_WASM=0
if cargo clippy --workspace --all-targets --locked -- -D warnings; then
    CLIPPY_NATIVE=1
fi
if cargo clippy --workspace --lib --locked --target wasm32-unknown-unknown -- -D warnings; then
    CLIPPY_WASM=1
fi
if [ "$CLIPPY_NATIVE" -eq 1 ] && [ "$CLIPPY_WASM" -eq 1 ]; then
    PASS_CLIPPY=1
fi

echo ""
echo "== gate: determinism"
WASM_BUILT=0
NATIVE_BUILT=0
DET_OK=1

if [ -z "$TARGET_DIR" ]; then
    echo "  cargo metadata failed"
    DET_OK=0
else
    echo "  step a: build wasm library"
    if cargo build --locked -p spacebench-wasm --lib --release --target wasm32-unknown-unknown && [ -f "$WASM_FILE" ]; then
        WASM_BUILT=1
    else
        DET_OK=0
    fi

    echo "  step b: build native_hash binary"
    if cargo build --locked -p spacebench-wasm --bin native_hash --release && [ -x "$NATIVE_BIN" ]; then
        NATIVE_BUILT=1
    else
        DET_OK=0
    fi

    echo "  step c: ABI probe on both sides"
    NATIVE_PROBE=""
    NODE_PROBE=""
    if [ "$NATIVE_BUILT" -eq 1 ]; then
        NATIVE_PROBE=$("$NATIVE_BIN" --probe 2>&1 || true)
    fi
    if [ "$WASM_BUILT" -eq 1 ]; then
        NODE_PROBE=$(node "$NODE_SCRIPT" "$WASM_FILE" --probe 2>&1 || true)
    fi
    echo "  probe native=$NATIVE_PROBE node=$NODE_PROBE"
    if [ "$NATIVE_PROBE" != "fedcba9876543210" ] || [ "$NODE_PROBE" != "fedcba9876543210" ]; then
        DET_OK=0
    fi

    echo "  step d: Step 1 scripted runs (15 pairs)"
    if [ "$NATIVE_BUILT" -eq 1 ] && [ "$WASM_BUILT" -eq 1 ]; then
        for seed in 1 2 3735928559; do
            for ticks in 0 1 7 1000 200000; do
                nh=$("$NATIVE_BIN" "$seed" "$ticks" 2>&1 || true)
                wh=$(node "$NODE_SCRIPT" "$WASM_FILE" "$seed" "$ticks" 2>&1 || true)
                if [ "$nh" = "$wh" ] && printf '%s' "$nh" | grep -Eq '^[0-9a-f]{16}$'; then
                    echo "  run seed=$seed ticks=$ticks native=$nh node=$wh -> match"
                else
                    echo "  run seed=$seed ticks=$ticks native=$nh node=$wh -> FAIL"
                    DET_OK=0
                fi
            done
        done
    else
        DET_OK=0
    fi
fi
if [ "$DET_OK" -eq 1 ]; then
    PASS_DETERMINISM=1
fi

echo ""
echo "== gate: dock_parity"
PARITY_OK=1
if [ "$NATIVE_BUILT" -eq 1 ] && [ "$WASM_BUILT" -eq 1 ]; then
    TMP_DIR=$(mktemp -d)
    trap 'rm -rf "$TMP_DIR"' EXIT INT TERM
    for tier in 1 2 3 4 5 6; do
        n_log="$TMP_DIR/native_t${tier}.log"
        w_log="$TMP_DIR/wasm_t${tier}.log"
        n_out=$("$NATIVE_BIN" --dock "$tier" 0 --dump-log "$n_log" 2>&1 || true)
        w_out=$(node "$NODE_SCRIPT" "$WASM_FILE" --dock "$tier" 0 --dump-log "$w_log" 2>&1 || true)
        w_rep=$(node "$NODE_SCRIPT" "$WASM_FILE" --replay "$tier" 0 "$n_log" 2>&1 || true)
        n_rep=$("$NATIVE_BIN" --replay "$tier" 0 "$w_log" 2>&1 || true)

        docked_ok=0
        case "$n_out" in
            "outcome=Docked holds=7 violations=0 "*) docked_ok=1 ;;
        esac

        if [ "$docked_ok" -eq 1 ] && [ "$n_out" = "$w_out" ] && [ "$n_out" = "$w_rep" ] && [ "$w_out" = "$n_rep" ]; then
            echo "  tier=$tier seed=0 closed-loop+cross-replay -> match ($n_out)"
        else
            echo "  tier=$tier seed=0 -> FAIL"
            echo "    native:      $n_out"
            echo "    wasm:        $w_out"
            echo "    wasm_replay: $w_rep"
            echo "    nat_replay:  $n_rep"
            PARITY_OK=0
        fi
    done
    rm -rf "$TMP_DIR"
else
    echo "  skipped (builds missing)"
    PARITY_OK=0
fi
if [ "$PARITY_OK" -eq 1 ]; then
    PASS_DOCK_PARITY=1
fi

echo ""
echo "== gate: text_parity"
TEXT_OK=1
if [ "$NATIVE_BUILT" -eq 1 ] && [ "$WASM_BUILT" -eq 1 ]; then
    echo "  wasm bytes: $(wc -c < "$WASM_FILE" | tr -d ' ')"
    TEXT_TMP=$(mktemp -d)
    trap 'rm -rf "$TEXT_TMP"' EXIT INT TERM
    for tier in 1 2 3 4 5 6; do
        t_actions="$TEXT_TMP/native_text_t${tier}.actions"
        t_native=$("$NATIVE_BIN" --text "$tier" 0 --dump-actions "$t_actions" 2>&1 || true)
        t_node=$(node "$NODE_SCRIPT" "$WASM_FILE" --text "$tier" 0 "$t_actions" 2>&1 || true)
        t_dock=$("$NATIVE_BIN" --dock "$tier" 0 2>&1 || true)

        docked_ok=0
        case "$t_native" in
            "outcome=Docked holds=7 violations=0 "*) docked_ok=1 ;;
        esac
        t_base="${t_native% text_fnv=*}"

        if [ "$docked_ok" -eq 1 ] && [ "$t_native" = "$t_node" ] && [ "$t_base" = "$t_dock" ]; then
            echo "  tier=$tier seed=0 text native+wasm -> match ($t_native)"
        else
            echo "  tier=$tier seed=0 text -> FAIL"
            echo "    native text: $t_native"
            echo "    wasm text:   $t_node"
            echo "    native dock: $t_dock"
            TEXT_OK=0
        fi
    done
    echo "  text-errors (wasm):"
    if t_errors=$(node "$NODE_SCRIPT" "$WASM_FILE" --text-errors 2>&1); then
        printf '%s\n' "$t_errors" | sed 's/^/    /'
    else
        printf '%s\n' "$t_errors" | sed 's/^/    /'
        echo "    text-errors exited nonzero"
        TEXT_OK=0
    fi
    rm -rf "$TEXT_TMP"
else
    echo "  skipped (builds missing)"
    TEXT_OK=0
fi
if [ "$TEXT_OK" -eq 1 ]; then
    PASS_TEXT_PARITY=1
fi

echo ""
echo "== gate: certification"
if [ "$NATIVE_BUILT" -eq 1 ]; then
    if "$NATIVE_BIN" --certify; then
        PASS_CERTIFICATION=1
    fi
else
    echo "  skipped (native_hash missing)"
fi

echo ""
ANY_FAIL=0
for pair in \
    "physics:$PASS_PHYSICS" \
    "clippy:$PASS_CLIPPY" \
    "determinism:$PASS_DETERMINISM" \
    "dock_parity:$PASS_DOCK_PARITY" \
    "text_parity:$PASS_TEXT_PARITY" \
    "certification:$PASS_CERTIFICATION"; do
    name=${pair%%:*}
    val=${pair##*:}
    if [ "$val" -eq 1 ]; then
        echo "PASS $name"
    else
        echo "FAIL $name"
        ANY_FAIL=1
    fi
done

exit "$ANY_FAIL"
