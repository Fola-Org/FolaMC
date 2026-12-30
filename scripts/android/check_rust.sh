#!/usr/bin/env bash
# Local check of the Android Rust crate — no .so, no packaging:
#   * `cargo check` of src/android/lib/mobile-java (folamc-mobile) for
#     aarch64-linux-android, with the NDK's clang wired in the way
#     build.sh's use_ndk_clang_for_rust does (CC_aarch64_linux_android /
#     AR_aarch64_linux_android / CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER
#     — launcher-core's crypto runs C build scripts when cross-building);
#   * `cargo test` of the pure-Rust bridge crate, when
#     src/android/lib/glbridge exists.
#
# Usage: check_rust.sh <repo-root>
#
# The NDK is FOLAMC_ANDROID_NDK, ANDROID_NDK_HOME or ANDROID_NDK_ROOT;
# else the system NDKs build.sh knows (/opt/android-ndk*, /usr/lib and
# /usr/local/android-ndk, <SDK>/ndk/*). Everything else in the
# environment (CARGO_TARGET_DIR, RUSTUP_TOOLCHAIN, CARGO_HOME, …) is
# passed through to cargo untouched.
set -euo pipefail

fail() { printf 'error: %s\n' "$*" >&2; exit 1; }
note() { printf 'note: %s\n' "$*" >&2; }

ROOT="${1:-}"
[ -n "$ROOT" ] || fail "usage: check_rust.sh <repo-root>"
CRATE="$ROOT/src/android/lib/mobile-java"
[ -f "$CRATE/Cargo.toml" ] \
    || fail "$CRATE is not the folamc-mobile crate — pass the repository root"

TARGET=aarch64-linux-android
TRIPLE_UP="${TARGET//-/_}"
TRIPLE_UP="${TRIPLE_UP^^}"

# rustup's default install location, when cargo is not on PATH.
if ! command -v cargo >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi
command -v cargo >/dev/null 2>&1 \
    || fail "cargo not found — install Rust (https://rustup.rs) or add ~/.cargo/bin to PATH"
if command -v rustup >/dev/null 2>&1 \
    && ! rustup target list --installed 2>/dev/null | grep -qx "$TARGET"; then
    fail "the rustup target $TARGET is not installed — run: rustup target add $TARGET"
fi

# ── The NDK ────────────────────────────────────────────────────────────
ndk=""
for candidate in "${FOLAMC_ANDROID_NDK:-}" "${ANDROID_NDK_HOME:-}" "${ANDROID_NDK_ROOT:-}" \
                 /opt/android-ndk /opt/android-ndk-* /usr/lib/android-ndk /usr/local/android-ndk \
                 "${FOLAMC_ANDROID_SDK:-}"/ndk/* "${ANDROID_HOME:-}"/ndk/* "${ANDROID_SDK_ROOT:-}"/ndk/*; do
    if [ -n "$candidate" ] && [ -d "$candidate/toolchains/llvm/prebuilt" ]; then
        ndk="$(cd "$candidate" && pwd)"
        break
    fi
done
[ -n "$ndk" ] || fail "no Android NDK found — set FOLAMC_ANDROID_NDK (or ANDROID_NDK_HOME) to an NDK directory; build.sh installs one under <SDK>/ndk/ when it needs it"

# ── The NDK's clang, the way build.sh hands it to the cc crate ─────────
bin="$(find "$ndk/toolchains/llvm/prebuilt" -maxdepth 2 -type d -name bin 2>/dev/null | head -1 || true)"
clang=""
if [ -n "$bin" ]; then
    # The lowest-API wrapper (aarch64-linux-android21-clang sorts first).
    clang="$(find "$bin" -maxdepth 1 -name "$TARGET*-clang" 2>/dev/null | sort | head -1 || true)"
fi
if [ -n "$clang" ]; then
    case ":$PATH:" in
        *":$bin:"*) ;;
        *) export PATH="$bin:$PATH" ;;
    esac
    export "CC_${TRIPLE_UP}=$clang"
    if [ -x "$bin/llvm-ar" ]; then export "AR_${TRIPLE_UP}=$bin/llvm-ar"; fi
    export "CARGO_TARGET_${TRIPLE_UP}_LINKER=$clang"
    echo "NDK: $ndk"
    echo "CC_${TRIPLE_UP}=$clang"
else
    # An NDK layout without the per-API wrappers: the caller wired the
    # compiler up (a wrapper outside the NDK directory) — keep it. The cc
    # crate reads the variable case-insensitively; both spellings count.
    cc_upper="CC_${TRIPLE_UP}"
    cc_lower="CC_${TARGET//-/_}"
    if [ -z "${!cc_upper:-}" ] && [ -z "${!cc_lower:-}" ]; then
        fail "no $TARGET<api>-clang under $ndk/toolchains/llvm/prebuilt — point FOLAMC_ANDROID_NDK at a full NDK, or export CC_${TRIPLE_UP}, AR_${TRIPLE_UP} and CARGO_TARGET_${TRIPLE_UP}_LINKER yourself"
    fi
    note "no $TARGET<api>-clang under $ndk — keeping CC_${TRIPLE_UP} from the environment"
fi

# ── cargo check for the Android target ─────────────────────────────────
echo "==> cargo check --target $TARGET (folamc-mobile)"
(cd "$CRATE" && cargo check --target "$TARGET")

# ── The pure-Rust bridge crate, when it exists ─────────────────────────
BRIDGE="$ROOT/src/android/lib/glbridge"
if [ -f "$BRIDGE/Cargo.toml" ]; then
    echo "==> cargo test (glbridge — the pure-Rust bridge crate)"
    (cd "$BRIDGE" && cargo test)
else
    note "$BRIDGE does not exist yet — the bridge crate's tests were skipped"
fi

echo "rust OK: cargo check --target $TARGET"
