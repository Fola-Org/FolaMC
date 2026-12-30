#!/usr/bin/env bash
# FolaMC build script (Linux / macOS / WSL hosts).
#
# Prompts for the targets to build:
#
#   Build for (0 Windows, 1 Linux, 2 MacOS, 3 Android)
#   > 0 1 3
#
# e.g. `0 1 3` builds Windows + Linux + Android and skips 2 (macOS).
# Separate numbers with spaces (or commas).
#
# Outputs live OUTSIDE src/, in the repository root's Build/ folder:
#
#   Build/windows/bin/folamc.exe + updater.exe
#                                      (+ Build/windows/folamc.zip — the
#                                      release archive: exe + updater.exe +
#                                      the .dlls it needs, NOT one
#                                      compacted .exe; Build/windows/
#                                      FolaMC-Installer-win-<arch>.exe —
#                                      (a Beta build: FolaMC-Beta-Installer-
#                                      win-<arch>.exe) —
#                                      the setup wizard — beside the
#                                      archive)
#   Build/linux/bin/folamc + updater  (raw cargo output — intermediate
#                                      staging, never shipped as-is)
#   Build/linux/folamc.appimage       (the launcher packed as an AppImage)
#   Build/linux/updater.appimage      (the updater helper packed as an
#                                      AppImage, same shape as the
#                                      launcher's)
#   Build/linux/folamc.zip            (the release payload FolaAssets'
#                                      LINUX entries point at: the two
#                                      .appimage files at the archive
#                                      root — no bin/, no raw ELF)
#   Build/linux/FolaMC-Installer-
#              (Beta: FolaMC-Beta-Installer-)
#              linux-<tag>.AppImage   (the installer wizard as its own
#                                      program — never inside the
#                                      FolaAssets payload; CI drafts
#                                      it on the FolaMC repo)
#   Build/macos/bin/folamc + updater  (+ Build/macos/FolaMC.app and the
#                                      folamc.dmg FolaAssets' Binary/MACOS
#                                      entry points points at)
#   Build/macos/FolaMC-Installer-
#              (Beta: FolaMC-Beta-Installer-)
#              macos-arm64.dmg        (the installer wizard as its own
#                                      program, not inside the payload)
#   Build/android/FolaMC-<version>-<abi>.apk   <- installable (org.fola.folamc)
#   Build/android/FolaMC-<version>-<abi>.aar   <- the same parts as an Android
#                                      library for a host app (FOLAMC_ANDROID_AAR=1
#                                      or --aar; see src/android/AAR.md)
#   Build/android/<abi>/libfolamc_mobile.{a,so,rlib}
#
# Arch tags: 'universal' is the universal x86-64 baseline (every
# 64-bit AMD/Intel PC — the one and only x86-64 flavor now), 'arm64'
# is every 64-bit ARM machine (Apple Silicon, Windows on ARM, Linux
# aarch64). 'amd64'/'intel64' still parse as legacy aliases of the
# x86-64 baseline. The tag names the installer wizard and the
# AppImage; CI sets it per leg — see --arch-tag below.
#
# Flag manager / flag chooser:
#
#   ./build.sh --targets "0 1 3" --android-abi "aarch64-linux-android" --lib-only
#   ./build.sh --choose-flags              # interactive menu for optional flags
#   ./build.sh --help
#
# Non-interactive use (env vars still work):
#
#   FOLAMC_TARGETS="0 1 3" ./build.sh
#
# Requirements: Rust (rustup). The Android target reuses a system NDK
# (e.g. Arch's `yay -S android-ndk`, installed under /opt/android-ndk*)
# or boots one through sdkmanager; the SDK build-tools + platform jar
# are bootstrapped once into Build/.cache/ (or an existing writable
# ANDROID_HOME / FOLAMC_ANDROID_SDK is reused). The NDK is needed even
# for the library flow: launcher-core's crypto (rustls' ring) runs C
# build scripts when cross-building. FOLAMC_ANDROID_LIB_ONLY=1 keeps
# the library-only flow for CI (no APK, no javac/aapt2). FOLAMC_ANDROID_AAR=1
# (or --aar) also packs the APK's parts as an Android library (.aar) for a
# host app — same sources, same .so, no dexing (the host app does that).
# Windows cross-builds from Linux need mingw-w64 (apt install mingw-w64).
#
# The APK dexing step downloads R8 from Google Maven / the R8 CI bucket
# (one-time, into Build/.cache/r8/) because build-tools 34.0.0's bundled
# D8 has a known NullPointerException on anonymous inner classes (the
# "Cannot invoke String.length() because <parameter1> is null" crash
# in com.android.tools.r8.graph.u2.<init>). R8 8.1.56+ fixes it.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"

BIN_NAME=folamc
CRATE_BIN=dayz-horizon-m3
OS_NAMES=(windows linux macos android)
ANDROID_ABIS="${FOLAMC_ANDROID_ABIS:-aarch64-linux-android armv7-linux-androideabi x86_64-linux-android}"
# R8 jar (bundles D8). 8.1.56 is the version Android's own docs recommend
# for the anonymous-inner-class NPE; override with FOLAMC_R8_VERSION.
R8_VERSION="${FOLAMC_R8_VERSION:-8.1.56}"

HOST="$(uname -s)"
case "$HOST" in
    Linux*) HOST=linux ;;
    Darwin*) HOST=macos ;;
    MINGW*|MSYS*|CYGWIN*) HOST=windows ;;
    *) HOST=unknown ;;
esac

say()  { printf '%s\n' "$*"; }
note() { printf 'note: %s\n' "$*" >&2; }
fail() { printf 'error: %s\n' "$*" >&2; exit 1; }

# rustup's default install location, when cargo is not on PATH.
if ! command -v cargo >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi
command -v cargo >/dev/null 2>&1 || fail "cargo not found — install Rust first: https://rustup.rs"

# ---------------------------------------------------------------------------
# Flag manager / CLI options
# ---------------------------------------------------------------------------

usage() {
    cat <<'EOF'
FolaMC build — flag manager

Usage:
  ./build.sh [options]

Options:
  -t, --targets "0 1 3"       Targets to build (0 Windows, 1 Linux, 2 MacOS, 3 Android)
  -a, --android-abi "abi..."  Android rust target triples (space-separated)
      --arch-tag universal|arm64
                               CPU flavor this build targets — names the
                               installer wizard (folamc-installer-<os>-<tag>)
                               and the AppImage.
                               universal = the x86-64 baseline (default on
                               Linux/Windows hosts; 'amd64'/'intel64' still
                               parse as legacy aliases of it), arm64 =
                               every 64-bit ARM machine (default on macOS
                               hosts; CI also uses it for the Windows-on-ARM
                               and Linux aarch64 legs)
      --version "0.1.2 Beta 3"  The version string the binaries carry (the
                               launcher's window, launcher.info, the
                               updater hand-off) — the same shape the
                               Build workflow composes from its form:
                               <version> <Channel> [label], e.g.
                               "0.1.2 Beta 3", "0.1.2 Release 1",
                               "0.1.2 Release Preview", or the plain
                               "0.1.2". A standalone "beta" word in it
                               makes the build a BETA: title "FolaMC
                               (Beta)", beta channel identity.
      --verid 4                The release-track number the updater
                               compares (r<N>/b<N> tags). Release and Beta
                               numbers come from the same field.
      --lib-only              Android: build only the Rust library artifacts (no APK)
      --aar                   Android: also pack the mobile parts as an Android
                              library (.aar) beside the APK — for a host app
                              that depends on FolaMC (default: off)
      --no-appimage           Linux: skip the AppImage step
      --clean                 Remove Build output directories before building
      --choose-flags          Interactively choose optional flags (Android ABI, lib-only, …)
  -h, --help                   Show this help

Environment variables (still supported):
  FOLAMC_TARGETS              Same as --targets
  FOLAMC_ARCH_TAG             Same as --arch-tag
  FOLAMC_ANDROID_ABIS         Same as --android-abi
  FOLAMC_ANDROID_LIB_ONLY=1   Same as --lib-only
  FOLAMC_ANDROID_AAR=1        Same as --aar (pack the .aar beside the .apk)
  FOLAMC_ANDROID_SDK          Reuse an existing SDK (must be writable for installs)
  FOLAMC_ANDROID_NDK          Reuse an existing NDK (e.g. /opt/android-ndk from yay)
  FOLAMC_R8_VERSION           R8 version to download (default: 8.1.56)
  FOLAMC_VERSION              Same as --version (a standalone "beta" word
                              makes a Beta build)
  FOLAMC_VERID                Same as --verid (a plain number)
  ANDROID_HOME / ANDROID_SDK_ROOT  Same as FOLAMC_ANDROID_SDK
EOF
}

TARGETS_ARG=""
ANDROID_ABIS_ARG=""
ARCH_TAG_ARG=""
VERSION_ARG=""
VERID_ARG=""
LIB_ONLY_FLAG=0
AAR_FLAG=0
NO_APPIMAGE_FLAG=0
CLEAN_FLAG=0
CHOOSE_FLAGS=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        -t|--targets)
            [ $# -ge 2 ] || fail "--targets requires a value"
            TARGETS_ARG="$2"; shift 2 ;;
        -a|--android-abi)
            [ $# -ge 2 ] || fail "--android-abi requires a value"
            ANDROID_ABIS_ARG="$2"; shift 2 ;;
        --arch-tag)
            [ $# -ge 2 ] || fail "--arch-tag requires a value (universal | arm64)"
            case "$2" in universal|amd64|intel64|arm64) ;; *) fail "--arch-tag must be universal or arm64 (amd64/intel64 are legacy aliases)" ;; esac
            ARCH_TAG_ARG="$2"; shift 2 ;;
        --version)
            [ $# -ge 2 ] || fail "--version requires a value (the version string, e.g. '0.1.1 beta')"
            VERSION_ARG="$2"; shift 2 ;;
        --verid)
            [ $# -ge 2 ] || fail "--verid requires a value (a plain number)"
            [[ "$2" =~ ^[0-9]+$ ]] || fail "--verid must be a plain number (got '$2')"
            VERID_ARG="$2"; shift 2 ;;
        --lib-only)
            LIB_ONLY_FLAG=1; shift ;;
        --aar)
            AAR_FLAG=1; shift ;;
        --no-appimage)
            NO_APPIMAGE_FLAG=1; shift ;;
        --clean)
            CLEAN_FLAG=1; shift ;;
        --choose-flags)
            CHOOSE_FLAGS=1; shift ;;
        -h|--help)
            usage; exit 0 ;;
        *)
            fail "unknown option: $1 (try --help)" ;;
    esac
done

if [ -n "$TARGETS_ARG" ]; then export FOLAMC_TARGETS="$TARGETS_ARG"; fi
if [ -n "$ANDROID_ABIS_ARG" ]; then export FOLAMC_ANDROID_ABIS="$ANDROID_ABIS_ARG"; fi
if [ -n "$ARCH_TAG_ARG" ]; then export FOLAMC_ARCH_TAG="$ARCH_TAG_ARG"; fi
if [ "$LIB_ONLY_FLAG" = 1 ]; then export FOLAMC_ANDROID_LIB_ONLY=1; fi
if [ "$AAR_FLAG" = 1 ]; then export FOLAMC_ANDROID_AAR=1; fi
if [ -n "$VERSION_ARG" ]; then export FOLAMC_VERSION="$VERSION_ARG"; fi
if [ -n "$VERID_ARG" ]; then export FOLAMC_VERID="$VERID_ARG"; fi

# The version pair this build bakes in: --version/--verid when given (the
# Build workflow passes the Version String + VersionID the run was
# dispatched with), else FOLAMC_VERSION/FOLAMC_VERID from the
# environment, else the in-source defaults in src/version.rs. A standalone
# "beta" word inside the version string makes the build a BETA (title
# "FolaMC (Beta)", beta channel identity). Echoed so the run log always
# shows the exact identity of the binaries.
if [ -n "${FOLAMC_VERID:-}" ] && ! [[ "$FOLAMC_VERID" =~ ^[0-9]+$ ]]; then
    fail "FOLAMC_VERID must be a plain number (got '$FOLAMC_VERID')"
fi
if [ -n "${FOLAMC_VERSION:-}" ]; then
    say "version identity: FOLAMC_VERSION='$FOLAMC_VERSION' FOLAMC_VERID='${FOLAMC_VERID:-<src/version.rs default>}'"
fi

# The installer family's name prefix: a standalone beta word in the
# version string (a Beta build) names the wizards FolaMC-Beta-Installer-*,
# a Release names them FolaMC-Installer-* — so a user downloading from
# the releases page can never mix the two up. The dmg volume title
# follows the same rule.
if printf '%s' "${FOLAMC_VERSION:-}" | grep -Eqi '(^|[[:space:]-])beta($|[[:space:]-])'; then
    INSTALLER_PREFIX="FolaMC-Beta-Installer"
    INSTALLER_DMG_TITLE="FolaMC Beta Installer"
else
    INSTALLER_PREFIX="FolaMC-Installer"
    INSTALLER_DMG_TITLE="FolaMC Installer"
fi
say "installer family: $INSTALLER_PREFIX-*"

# The release arch tag: the CPU flavor this build targets. 'universal'
# is the universal x86-64 baseline (default everywhere except Apple
# Silicon — the old amd64/intel64 flavors folded into it), 'arm64'
# every 64-bit ARM machine (Apple Silicon, Windows on ARM, Linux
# aarch64). The tag names the installer wizard + AppImage; the
# binaries themselves stay folamc / updater / folamc-installer inside
# cargo's target dir.
ARCH_TAG="${FOLAMC_ARCH_TAG:-}"
if [ -z "$ARCH_TAG" ]; then
    case "$HOST" in
        macos) ARCH_TAG=arm64 ;;
        *)     ARCH_TAG=universal ;;
    esac
fi

if [ -n "${FOLAMC_ANDROID_ABIS:-}" ]; then
    ANDROID_ABIS="$FOLAMC_ANDROID_ABIS"
fi

clean_outputs() {
    say "==> clean: removing previous build outputs (keeping caches)"
    rm -rf Build/windows Build/linux Build/macos Build/android \
           Build/.apk-work Build/.aar-work Build/.appimage Build/.linux-zip
}

# ---------------------------------------------------------------------------
# Target picker
# ---------------------------------------------------------------------------

pick_targets() {
    local answer token
    if [ -n "${FOLAMC_TARGETS:-}" ]; then
        answer="$FOLAMC_TARGETS"
    elif [ -n "${DAYZMC_TARGETS:-}" ]; then
        answer="$DAYZMC_TARGETS"
    elif [ -t 0 ]; then
        say "FolaMC build"
        say ""
        say "Build for (0 Windows, 1 Linux, 2 MacOS, 3 Android)"
        read -r -p "> " answer || fail "no input"
    else
        fail "no targets given — run ./build.sh in a terminal, or set FOLAMC_TARGETS (e.g. '0 1 3')"
    fi

    TARGETS=()
    for token in $(echo "$answer" | tr ',' ' '); do
        case "$token" in
            0|1|2|3)
                local name="${OS_NAMES[$token]}"
                local dup=0
                local t
                for t in "${TARGETS[@]:-}"; do [ "$t" = "$name" ] && dup=1; done
                [ "$dup" = 0 ] && TARGETS+=("$name")
                ;;
            *) fail "unknown target '$token' (use numbers 0-3, e.g. '0 1 3')" ;;
        esac
    done
    [ "${#TARGETS[@]}" -gt 0 ] || fail "nothing selected"
}

choose_android_flags() {
    local android_selected=0 t
    for t in "${TARGETS[@]}"; do [ "$t" = android ] && android_selected=1; done
    [ "$android_selected" = 1 ] || return 0

    if [ -z "${FOLAMC_ANDROID_ABIS:-}" ] && { [ "$CHOOSE_FLAGS" = 1 ] || [ -t 0 ]; }; then
        say ""
        say "Android ABIs (space-separated rust triples, default: aarch64-linux-android)"
        read -r -p "> " abi_answer || true
        if [ -n "${abi_answer:-}" ]; then
            export FOLAMC_ANDROID_ABIS="$abi_answer"
            ANDROID_ABIS="$FOLAMC_ANDROID_ABIS"
        fi
    fi

    if [ "${FOLAMC_ANDROID_LIB_ONLY:-0}" != "1" ] && { [ "$CHOOSE_FLAGS" = 1 ] || [ -t 0 ]; }; then
        say ""
        read -r -p "Build only the Rust libraries for Android (no APK)? [y/N] " lib_answer || true
        case "${lib_answer:-}" in
            [yY]*) export FOLAMC_ANDROID_LIB_ONLY=1 ;;
        esac
    fi
}

# ---------------------------------------------------------------------------
# Launcher (desktop)
# ---------------------------------------------------------------------------

launcher_bin_path() {
    if [ -n "$1" ]; then echo "target/$1/release/$CRATE_BIN"; else echo "target/release/$CRATE_BIN"; fi
}

build_launcher() {
    local os="$1" triple=""
    # The desktop release is a family, not one file: the launcher
    # (dayz-horizon-m3), the updater helper (folamc-updater) and the
    # installer wizard (folamc-installer). A plain `cargo build` in the
    # workspace root only builds the ROOT crate — which is why the
    # release .zip used to carry a lone folamc.exe — so --workspace is
    # what makes all three land in target/release together.
    local cargo_args=(--release --workspace)

    case "$os" in
        windows)
            if [ "$HOST" != windows ]; then
                command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1 \
                    || { note "windows: cross-building needs mingw-w64 (apt install mingw-w64), or run build.bat on Windows — skipped"; return 1; }
                rustup target add x86_64-pc-windows-gnu >/dev/null 2>&1 || true
                triple=x86_64-pc-windows-gnu
                cargo_args+=(--target "$triple")
            fi
            ;;
        linux)
            [ "$HOST" = linux ] \
                || { note "linux: build on a Linux host — skipped"; return 1; }
            ;;
        macos)
            [ "$HOST" = macos ] \
                || { note "macos: needs a macOS host (or osxcross) — skipped"; return 1; }
            ;;
    esac

    say "==> launcher: cargo build --release --workspace${triple:+ ($triple)}"
    if ! cargo build "${cargo_args[@]}"; then
        note "launcher build failed for $os"
        return 1
    fi

    local outdir="Build/$os/bin"
    mkdir -p "$outdir"
    local bin ext=""
    [ "$os" = windows ] && ext=".exe"
    bin="$(launcher_bin_path "$triple")$ext"
    [ -f "$bin" ] || fail "launcher binary not found at $bin"
    cp "$bin" "$outdir/$BIN_NAME$ext"
    say "    -> $outdir/$BIN_NAME$ext"

    # The updater helper ships beside the launcher: the launcher writes
    # its update.info hand-off file next to it and starts it right before
    # quitting. The installer wizard is the standalone program a user
    # runs to install the launcher: on Windows the program IS the .exe
    # (folamc-installer-win-<arch>.exe, one folder up beside the
    # archives); on Linux/macOS the program is the platform package
    # (.AppImage / .dmg) the later steps build, so only the raw binary
    # is staged into bin/ here. cargo built everything with --workspace
    # above; copy whatever exists without failing a partial build.
    local bin_dir sidekick os_tag
    bin_dir="$(dirname "$bin")"
    case "$os" in
        windows) os_tag=win ;;
        linux)   os_tag=linux ;;
        macos)   os_tag=macos ;;
    esac
    for sidekick in updater folamc-installer; do
        if [ -f "$bin_dir/$sidekick$ext" ]; then
            if [ "$sidekick" = updater ]; then
                cp "$bin_dir/$sidekick$ext" "$outdir/$sidekick$ext"
                say "    -> $outdir/$sidekick$ext"
            elif [ "$os" = windows ]; then
                cp "$bin_dir/$sidekick$ext" "Build/$os/$INSTALLER_PREFIX-$os_tag-$ARCH_TAG$ext"
                say "    -> Build/$os/$INSTALLER_PREFIX-$os_tag-$ARCH_TAG$ext (the installer wizard)"
            else
                cp "$bin_dir/$sidekick$ext" "$outdir/$sidekick$ext"
                say "    -> $outdir/$sidekick$ext (raw — packed below into the installer program)"
                cp "$bin_dir/$sidekick$ext" "Build/$os/$INSTALLER_PREFIX-$os_tag-$ARCH_TAG$ext"
                say "    -> Build/$os/$INSTALLER_PREFIX-$os_tag-$ARCH_TAG$ext (the installer wizard)"
            fi
        else
            note "$os: $sidekick$ext was not built — the release family is incomplete"
        fi
    done

    # The Windows release ships as a .zip that carries folamc.exe + the
    # .dlls it needs (NOT one compacted .exe): FolaAssets' index points
    # WINDOWS=Binary/WINDOWS/1/folamc.zip and
    # WINDOWS_UPDATE=Binary/WINDOWS/1/Update/folamc.zip at exactly this
    # archive (the release step copies it to both paths).
    if [ "$os" = windows ]; then
        collect_windows_dlls "$triple" "$outdir"
        package_windows_zip "$outdir"
    fi
}

# Copy the MinGW runtime DLLs the built launcher imports into the bin
# folder — a GNU-toolchain build links libgcc/libwinpthread/libstdc++
# dynamically, so the .zip must carry them. The import list comes from
# the binary itself (objdump); system DLLs (kernel32, ws2_32, …) are
# skipped, everything else is searched in the toolchain's directories.
collect_windows_dlls() {
    local triple="$1" outdir="$2"
    local bin="$outdir/$BIN_NAME.exe"
    [ -f "$bin" ] || return 0

    local objdump=""
    if [ -n "$triple" ]; then
        objdump="${triple}-objdump"
    elif command -v objdump >/dev/null 2>&1; then
        objdump="objdump"
    else
        return 0
    fi
    command -v "$objdump" >/dev/null 2>&1 || return 0

    # DLLs Windows always provides — never bundled.
    local system_dlls="advapi32 bcrypt cfgmgr32 combase comctl32 comdlg32 crypt32 dnsapi dwmapi gdi32 gdiplus glu32 imm32 iphlpapi kernel32 ksuser mf mfplat mfreadwrite mp Ole32 oleaut32 opengl32 propsys rasapi32 rpcrt4 secur32 setupapi shell32 shlwapi user32 uxtheme vcruntime140 vcruntime140_1 vcruntime140_thread_wait msvcp140 msvcp140_1 msvcp140_2 msvcp140_atomic_wait msvcp140_codecvt_ids ucrtbase ntdll version winmm ws2_32 wsock32"
    local gcc=""
    [ -n "$triple" ] && gcc="${triple}-gcc" && command -v "$gcc" >/dev/null 2>&1 || gcc=""

    "$objdump" -p "$bin" 2>/dev/null | awk '/DLL Name:/{print $3}' | while read -r dll; do
        [ -n "$dll" ] || continue
        local base="${dll%.*}"
        local base_lower
        base_lower="$(printf '%s' "$base" | tr '[:upper:]' '[:lower:]')"
        local is_system=0
        local sys
        for sys in $system_dlls; do
            [ "$base_lower" = "$sys" ] && is_system=1 && break
        done
        [ "$is_system" = 0 ] || continue
        # Already bundled? Skip.
        [ -f "$outdir/$dll" ] && continue
        # Find the DLL in the toolchain (its bin dir next to gcc, or the
        # lib search dirs).
        local found=""
        if [ -n "$gcc" ]; then
            local gccbin
            gccbin="$(dirname "$(command -v "$gcc")")"
            [ -f "$gccbin/$dll" ] && found="$gccbin/$dll"
        fi
        if [ -z "$found" ] && [ -n "$triple" ]; then
            local search
            search="/usr/lib/gcc/$triple /usr/$triple/lib /usr/$triple/bin /usr/x86_64-w64-mingw32/lib /usr/share/mingw-w64/toolchain-x86_64/x86_64-w64-mingw32/lib"
            for dir in $search; do
                [ -f "$dir/$dll" ] && found="$dir/$dll" && break
            done
        fi
        if [ -n "$found" ]; then
            cp "$found" "$outdir/"
            say "    -> $outdir/$dll"
        else
            note "windows: $dll is imported but was not found in the toolchain — the .zip may need it"
        fi
    done
}

# Zip the Windows bin folder (folamc.exe + updater.exe + .dlls) into
# Build/windows/folamc.zip — the artifact FolaAssets publishes.
package_windows_zip() {
    local outdir="$1"
    local zippath="Build/windows/folamc.zip"
    rm -f "$zippath"
    if command -v zip >/dev/null 2>&1; then
        (cd "$outdir" && zip -q -X "$ROOT/$zippath" ./*) || { note "windows: zip failed"; return 1; }
    else
        # No `zip`: python's zipfile writes the same archive.
        command -v python3 >/dev/null 2>&1 || { note "windows: no zip tool — the .zip step was skipped"; return 1; }
        python3 - "$outdir" "$ROOT/$zippath" <<'PYEOF'
import sys, zipfile, os
src, dest = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(dest, "w", zipfile.ZIP_DEFLATED) as z:
    for name in sorted(os.listdir(src)):
        z.write(os.path.join(src, name), name)
PYEOF
    fi
    say "    -> $zippath (exe + dlls, for FolaAssets Binary/WINDOWS)"
}

# Zip the Linux payload into Build/linux/folamc.zip — the artifact
# FolaAssets publishes as Binary/LINUX_UNIVERSAL|LINUX_ARM/<VERSIONID>/
# folamc.zip. The payload is the AppImage pair — folamc.appimage +
# updater.appimage — zipped FLAT at the archive root. Nothing from
# Build/linux/bin/ travels inside it: bin/ is the raw-ELF staging area
# (cargo's output), the shipped shape is the AppImages. The installer
# wizard extracts exactly this archive into the install folder, and the
# updater replaces the install with its contents — both operate on the
# same two files, no bin/ layer anywhere.
package_linux_zip() {
    local zippath="Build/linux/folamc.zip"
    local launcher_appimage="Build/linux/folamc.appimage"
    local updater_appimage="Build/linux/updater.appimage"
    [ -f "$launcher_appimage" ] || { note "linux: $launcher_appimage is missing — the .zip step was skipped"; return 1; }
    [ -f "$updater_appimage" ]  || { note "linux: $updater_appimage is missing — the .zip step was skipped"; return 1; }

    # Stage OUTSIDE bin/: the folder that gets packed carries exactly
    # the two AppImages and nothing else — no bin/ directory, no raw
    # binaries, only what the archive should contain.
    local stage="Build/.linux-zip"
    rm -rf "$stage"
    mkdir -p "$stage"
    cp "$launcher_appimage" "$stage/folamc.appimage"
    cp "$updater_appimage"  "$stage/updater.appimage"
    # Whatever mode the AppImage tool left on its output, the payload
    # ships executable — an AppImage without +x is a dead file.
    chmod 755 "$stage/folamc.appimage" "$stage/updater.appimage"

    rm -f "$zippath"

    if command -v zip >/dev/null 2>&1; then
        (cd "$stage" && zip -q -X "$ROOT/$zippath" ./*) \
            || { note "linux: zip failed"; return 1; }
    elif command -v python3 >/dev/null 2>&1; then
        # No `zip`: python's zipfile writes the same archive — with the
        # executable bit preserved, so the AppImages stay runnable after
        # the installer unpacks them.
        python3 - "$stage" "$ROOT/$zippath" <<'PYEOF'
import sys, zipfile, os
src, dest = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(dest, "w", zipfile.ZIP_DEFLATED) as z:
    for name in sorted(os.listdir(src)):
        info = zipfile.ZipInfo(name)
        # 0o755 regular file, so the payload stays executable.
        info.external_attr = 0o100755 << 16
        with open(os.path.join(src, name), "rb") as f:
            z.writestr(info, f.read())
PYEOF
    else
        note "linux: no zip tool — the .zip step was skipped"
        return 1
    fi
    say "    -> $zippath (folamc.appimage + updater.appimage at the root — no bin/, for FolaAssets Binary/LINUX)"
}

# ---------------------------------------------------------------------------
# Linux AppImage
# ---------------------------------------------------------------------------

build_appimage() {
    if [ "$NO_APPIMAGE_FLAG" = 1 ]; then
        note "appimage: skipped (--no-appimage)"
        return 0
    fi

    # appimagetool is fetched per real machine arch (x86_64 on the
    # universal runners, aarch64 on the ARM64 runner). The AppImage
    # files themselves carry plain names — folamc.appimage /
    # updater.appimage — because the release path
    # (Binary/LINUX_UNIVERSAL|LINUX_ARM/<VERSIONID>/folamc.zip) is what
    # tells the CPU family apart, not the file name inside the zip.
    local tool_arch
    tool_arch="$(uname -m)"

    local cache="Build/.cache/appimagetool-$tool_arch"
    if [ ! -x "$cache/squashfs-root/AppRun" ]; then
        say "==> appimagetool: fetching (one-time, into $cache)"
        mkdir -p "$cache"
        curl -sSfL \
            "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$tool_arch.AppImage" \
            -o "$cache/tool.AppImage" \
            || { note "appimage: could not download appimagetool — skipped"; return 1; }
        chmod +x "$cache/tool.AppImage"
        (cd "$cache" && ./tool.AppImage --appimage-extract >/dev/null) \
            || { note "appimage: could not extract appimagetool — skipped"; return 1; }
    fi

    local icon="src/lib/ui-kit/src/assets/512/Try2hardx/launcher.png"

    # --- the launcher: folamc.appimage ---
    local appdir="Build/.appimage/FolaMC.AppDir"
    rm -rf "$appdir"
    mkdir -p "$appdir/usr/bin" "$appdir/usr/share/icons/hicolor/512x512/apps"

    cp "Build/linux/bin/$BIN_NAME" "$appdir/usr/bin/"
    if [ -f "$icon" ]; then
        cp "$icon" "$appdir/usr/share/icons/hicolor/512x512/apps/$BIN_NAME.png"
        cp "$icon" "$appdir/$BIN_NAME.png"
    fi

    cat > "$appdir/$BIN_NAME.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=FolaMC
Comment=A modern, high-performance Rust and Java Minecraft Launcher crafted with Material You (Material UI 3) design.
Exec=folamc
Icon=folamc
Terminal=false
Categories=Game;
DESKTOP

    printf '#!/bin/sh\nexec "$(dirname "$0")/usr/bin/folamc" "$@"\n' > "$appdir/AppRun"
    chmod +x "$appdir/AppRun"

    "$cache/squashfs-root/AppRun" "$appdir" "Build/linux/folamc.appimage" \
        || { note "appimage: building folamc.appimage failed"; return 1; }
    say "    -> Build/linux/folamc.appimage"

    # --- the updater: updater.appimage (the same shape, one binary
    # deeper — the updater helper gets the AppImage treatment too, so
    # the install folder holds the same file type for both) ---
    if [ ! -f "Build/linux/bin/updater" ]; then
        note "appimage: the updater binary was not built — no updater.appimage, the .zip would be incomplete"
        return 1
    fi
    local updir="Build/.appimage/FolaMC-Updater.AppDir"
    rm -rf "$updir"
    mkdir -p "$updir/usr/bin" "$updir/usr/share/icons/hicolor/512x512/apps"

    cp "Build/linux/bin/updater" "$updir/usr/bin/"
    if [ -f "$icon" ]; then
        # The updater has no icon of its own; it rides the launcher's
        # 512px icon under the updater's id.
        cp "$icon" "$updir/usr/share/icons/hicolor/512x512/apps/updater.png"
        cp "$icon" "$updir/updater.png"
    fi

    cat > "$updir/updater.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=FolaMC Updater
Comment=The FolaMC updater helper, packed as an AppImage.
Exec=updater
Icon=updater
Terminal=false
Categories=Utility;
DESKTOP

    printf '#!/bin/sh\nexec "$(dirname "$0")/usr/bin/updater" "$@"\n' > "$updir/AppRun"
    chmod +x "$updir/AppRun"

    "$cache/squashfs-root/AppRun" "$updir" "Build/linux/updater.appimage" \
        || { note "appimage: building updater.appimage failed"; return 1; }
    say "    -> Build/linux/updater.appimage"

    # --- the installer wizard: folamc-installer-linux-<tag>.AppImage ---
    # The installer is a program users download and run (drafted on the
    # FolaMC repo, never inside the FolaAssets payload family), so it
    # gets the same AppImage treatment: one self-contained file with
    # its own icon and desktop id, named after the leg's CPU family.
    if [ ! -f "Build/linux/bin/folamc-installer" ]; then
        note "appimage: the installer wizard binary was not built — no installer AppImage"
        return 1
    fi
    local wdir="Build/.appimage/FolaMC-Installer.AppDir"
    rm -rf "$wdir"
    mkdir -p "$wdir/usr/bin" "$wdir/usr/share/icons/hicolor/512x512/apps"

    cp "Build/linux/bin/folamc-installer" "$wdir/usr/bin/"
    if [ -f "$icon" ]; then
        cp "$icon" "$wdir/usr/share/icons/hicolor/512x512/apps/folamc-installer.png"
        cp "$icon" "$wdir/folamc-installer.png"
    fi

    cat > "$wdir/folamc-installer.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=FolaMC Installer
Comment=The FolaMC installer wizard — installs the launcher from FolaAssets.
Exec=folamc-installer
Icon=folamc-installer
Terminal=false
Categories=Utility;
DESKTOP

    printf '#!/bin/sh\nexec "$(dirname "$0")/usr/bin/folamc-installer" "$@"\n' > "$wdir/AppRun"
    chmod +x "$wdir/AppRun"

    "$cache/squashfs-root/AppRun" "$wdir" "Build/linux/$INSTALLER_PREFIX-linux-$ARCH_TAG.AppImage" \
        || { note "appimage: building the installer AppImage failed"; return 1; }
    say "    -> Build/linux/$INSTALLER_PREFIX-linux-$ARCH_TAG.AppImage (the installer wizard — a program, not a zip)"
}

# ---------------------------------------------------------------------------
# macOS .app bundle + .dmg
# ---------------------------------------------------------------------------

# Grow a full .icns out of the launcher's 512px icon. sips + iconutil
# only exist on macOS; best-effort — a missing icon never fails the
# release, callers just note the failure.
macos_make_icns() { # $1 = the .icns file to write
    local out="$1" icon_src="src/lib/ui-kit/src/assets/512/Try2hardx/launcher.png"
    [ -f "$icon_src" ] || return 1
    command -v iconutil >/dev/null 2>&1 || return 1
    local iconset="Build/.dmg-icon.iconset" size png
    rm -rf "$iconset"
    mkdir -p "$iconset"
    for size in 16 32 128 256 512; do
        png="$iconset/icon_${size}x${size}.png"
        sips -z "$size" "$size" "$icon_src" --out "$png" >/dev/null 2>&1 || true
        png="$iconset/icon_${size}x${size}@2x.png"
        sips -z $((size * 2)) $((size * 2)) "$icon_src" --out "$png" >/dev/null 2>&1 || true
    done
    iconutil -c icns "$iconset" -o "$out" >/dev/null 2>&1 || { rm -rf "$iconset"; return 1; }
    rm -rf "$iconset"
}

# Wrap a folder into a UDZO .dmg, with the free-and-retry fallback:
# hdiutil sizes the image from the folder and needs temp room to write
# it, and a full system volume is the one thing it cannot work around.
# The cargo build intermediates are dead weight once the binaries are
# staged — drop them for headroom and try the image once more.
macos_write_dmg() { # $1 = volume name, $2 = source folder, $3 = out .dmg
    local volname="$1" src="$2" out="$3"
    rm -f "$out"
    if hdiutil create -volname "$volname" -srcfolder "$src" -ov -format UDZO "$out" >/dev/null; then
        return 0
    fi
    note "dmg: hdiutil failed for $out — freeing cargo build intermediates and retrying"
    df -h . 2>/dev/null | sed 's/^/    /' || true
    rm -rf target/release/build target/release/incremental 2>/dev/null || true
    hdiutil create -volname "$volname" -srcfolder "$src" -ov -format UDZO "$out" >/dev/null
}

# Assemble Build/macos/FolaMC.app (launcher + updater inside
# Contents/MacOS, the icon converted to a real .icns) and wrap it into
# Build/macos/folamc.dmg — the artifact FolaAssets publishes as
# Binary/MACOS/1/folamc.dmg. The installer wizard places a .dmg for its
# native flow, and the updater mounts it and copies the contents over
# the running install, so the .app inside is the update payload itself.
build_macos_dmg() {
    [ "$HOST" = macos ] || { note "macos dmg: needs a macOS host (hdiutil) — skipped"; return 1; }

    local appdir="Build/macos/FolaMC.app"
    rm -rf "$appdir"
    mkdir -p "$appdir/Contents/MacOS" "$appdir/Contents/Resources"

    cp "Build/macos/bin/$BIN_NAME" "$appdir/Contents/MacOS/$BIN_NAME"
    if [ -f "Build/macos/bin/updater" ]; then
        cp "Build/macos/bin/updater" "$appdir/Contents/MacOS/updater"
    else
        note "macos dmg: the updater helper was not built — the .app ships without it"
    fi

    # The app version (Info.plist wants it): read it out of the
    # workspace manifest instead of hardcoding a number that rots.
    local ver
    ver="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)"
    [ -n "$ver" ] || ver="0.1.0"

    if macos_make_icns "$appdir/Contents/Resources/AppIcon.icns"; then
        say "    -> FolaMC.app/Contents/Resources/AppIcon.icns"
    else
        note "macos dmg: the .icns conversion failed — the .app ships without an icon"
    fi

    cat > "$appdir/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>FolaMC</string>
    <key>CFBundleDisplayName</key><string>FolaMC</string>
    <key>CFBundleIdentifier</key><string>org.fola.folamc</string>
    <key>CFBundleVersion</key><string>$ver</string>
    <key>CFBundleShortVersionString</key><string>$ver</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleExecutable</key><string>folamc</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.games</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

    # Ad-hoc signature (no identity, no Apple account): arm64 Gatekeeper
    # refuses to run fully unsigned downloads at all, while an ad-hoc
    # signed bundle gets the right-click > Open escape hatch.
    if command -v codesign >/dev/null 2>&1; then
        if codesign --force --sign - "$appdir" >/dev/null 2>&1; then
            say "    -> FolaMC.app ad-hoc signed"
        else
            note "macos dmg: the ad-hoc codesign failed — the .app stays unsigned"
        fi
    fi

    say "    -> Build/macos/FolaMC.app ($BIN_NAME + updater)"

    if ! command -v hdiutil >/dev/null 2>&1; then
        note "macos dmg: hdiutil not found — the .dmg step was skipped"
        return 1
    fi
    if ! macos_write_dmg "FolaMC" "$appdir" "Build/macos/folamc.dmg"; then
        note "macos dmg: hdiutil failed"
        return 1
    fi
    say "    -> Build/macos/folamc.dmg (FolaMC.app, for FolaAssets Binary/MACOS)"
}

# The installer wizard as its own program: a FolaMC Installer.app
# (wizard + icon, ad-hoc signed) wrapped into its own dmg — the file a
# user mounts and runs to install the launcher. It never rides the
# FolaAssets payload family; CI drafts it on the FolaMC repo instead.
build_macos_installer_dmg() {
    [ "$HOST" = macos ] || { note "macos installer dmg: needs a macOS host (hdiutil) — skipped"; return 1; }
    [ -f "Build/macos/bin/folamc-installer" ] \
        || { note "macos installer dmg: the wizard binary was not built"; return 1; }

    local appdir="Build/macos/FolaMC Installer.app"
    rm -rf "$appdir"
    mkdir -p "$appdir/Contents/MacOS" "$appdir/Contents/Resources"

    cp "Build/macos/bin/folamc-installer" "$appdir/Contents/MacOS/folamc-installer"

    local ver
    ver="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)"
    [ -n "$ver" ] || ver="0.1.0"

    if macos_make_icns "$appdir/Contents/Resources/AppIcon.icns"; then
        say "    -> FolaMC Installer.app/Contents/Resources/AppIcon.icns"
    else
        note "macos installer dmg: the .icns conversion failed — the installer ships without an icon"
    fi

    cat > "$appdir/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>FolaMC Installer</string>
    <key>CFBundleDisplayName</key><string>FolaMC Installer</string>
    <key>CFBundleIdentifier</key><string>org.fola.folamc.installer</string>
    <key>CFBundleVersion</key><string>$ver</string>
    <key>CFBundleShortVersionString</key><string>$ver</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleExecutable</key><string>folamc-installer</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

    if command -v codesign >/dev/null 2>&1; then
        if codesign --force --sign - "$appdir" >/dev/null 2>&1; then
            say "    -> FolaMC Installer.app ad-hoc signed"
        else
            note "macos installer dmg: the ad-hoc codesign failed — the installer stays unsigned"
        fi
    fi

    say "    -> Build/macos/FolaMC Installer.app"

    if ! command -v hdiutil >/dev/null 2>&1; then
        note "macos installer dmg: hdiutil not found — the .dmg step was skipped"
        return 1
    fi
    if ! macos_write_dmg "$INSTALLER_DMG_TITLE" "$appdir" "Build/macos/$INSTALLER_PREFIX-macos-$ARCH_TAG.dmg"; then
        note "macos installer dmg: hdiutil failed"
        return 1
    fi
    say "    -> Build/macos/$INSTALLER_PREFIX-macos-$ARCH_TAG.dmg (the installer wizard — a program, not a zip)"
}

# ---------------------------------------------------------------------------
# Android
# ---------------------------------------------------------------------------

android_abi_dir() {
    case "$1" in
        aarch64-linux-android)   echo "arm64-v8a" ;;
        armv7-linux-androideabi) echo "armeabi-v7a" ;;
        i686-linux-android)      echo "x86" ;;
        x86_64-linux-android)    echo "x86_64" ;;
        *) return 1 ;;
    esac
}

android_abi_label() {
    case "$1" in
        aarch64-linux-android)   echo "arm64" ;;
        armv7-linux-androideabi) echo "arm32" ;;
        i686-linux-android)      echo "x86" ;;
        x86_64-linux-android)    echo "x86_64" ;;
        *) echo "unknown" ;;
    esac
}

extract_zip() {
    if command -v unzip >/dev/null 2>&1; then
        unzip -q "$1" -d "$2"
    elif command -v python3 >/dev/null 2>&1; then
        python3 - "$1" "$2" <<'PYEXTRACT'
import sys, zipfile
zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])
PYEXTRACT
        find "$2" -type d -name bin -exec chmod +x {} + 2>/dev/null || true
        find "$2" -type f -path '*/bin/*' -exec chmod +x {} + 2>/dev/null || true
    else
        return 1
    fi
}

# Add files/dirs to an existing zip archive (the .apk).
#   $1 = archive path
#   $2 = base directory (entry names are made relative to this)
#   $3 = "store" (no compression) or "deflate"
#   $4+ = paths relative to $2; directories are walked recursively
#
# Uses python3 if available, else `zip`. Neither is guaranteed on a bare
# Arch install — `zip` in particular is not in the base group, which is
# why the build used to die with "zip: command not found" after d8
# succeeded.
zip_add_to_archive() {
    local apk="$1" base="$2" mode="$3"; shift 3

    if command -v python3 >/dev/null 2>&1; then
        python3 - "$apk" "$base" "$mode" "$@" <<'PYZIPADD'
import sys, zipfile, os
apk, base, mode = sys.argv[1], sys.argv[2], sys.argv[3]
paths = sys.argv[4:]
comp = zipfile.ZIP_STORED if mode == 'store' else zipfile.ZIP_DEFLATED
with zipfile.ZipFile(apk, 'a', zipfile.ZIP_DEFLATED) as z:
    for p in paths:
        full = os.path.join(base, p)
        if os.path.isdir(full):
            for root, _, files in os.walk(full):
                for f in files:
                    fp = os.path.join(root, f)
                    arc = os.path.relpath(fp, base).replace(os.sep, '/')
                    z.write(fp, arc, compress_type=comp)
        elif os.path.isfile(full):
            arc = os.path.relpath(full, base).replace(os.sep, '/')
            z.write(full, arc, compress_type=comp)
        else:
            sys.stderr.write("error: missing %s\n" % full)
            sys.exit(1)
PYZIPADD
        return $?
    fi

    if command -v zip >/dev/null 2>&1; then
        local -a zflags=(-q -X)
        [ "$mode" = "store" ] && zflags+=(-0)
        (cd "$base" && zip "${zflags[@]}" "$apk" "$@") >/dev/null
        return $?
    fi

    printf 'error: neither python3 nor zip is available; install one (pacman -S python, or pacman -S zip) and rerun\n' >&2
    return 1
}

_dir_writable() {
    local d="$1"
    while [ -n "$d" ] && [ ! -e "$d" ]; do d="$(dirname "$d")"; done
    [ -n "$d" ] && [ -d "$d" ] && [ -w "$d" ]
}

ensure_android_jdk() {
    if command -v javac >/dev/null 2>&1 && command -v keytool >/dev/null 2>&1 \
       && command -v java >/dev/null 2>&1; then
        return 0
    fi
    local jdk="Build/.cache/jdk-17"
    if [ -x "$jdk/bin/javac" ]; then
        export JAVA_HOME="$ROOT/$jdk"
        export PATH="$ROOT/$jdk/bin:$PATH"
        return 0
    fi
    local arch=x64
    [ "$(uname -m)" = aarch64 ] && arch=aarch64
    say "==> android: no JDK found — fetching Temurin 17 (one-time, ~190 MB, into $jdk)"
    mkdir -p "Build/.cache"
    local tar="Build/.cache/temurin17.tar.gz"
    if ! curl -sSfL -o "$tar" \
        "https://api.adoptium.net/v3/binary/latest/17/ga/linux/$arch/jdk/hotspot/normal/eclipse"; then
        note "android: could not download the JDK — install one (e.g. 'sudo apt install openjdk-17-jdk') and rerun"
        return 1
    fi
    rm -rf "Build/.cache/jdk-17-extract" "$jdk"
    mkdir -p "Build/.cache/jdk-17-extract"
    if ! tar -xzf "$tar" -C "Build/.cache/jdk-17-extract"; then
        note "android: could not unpack the JDK download"
        return 1
    fi
    mv "Build/.cache/jdk-17-extract"/* "$jdk"
    rm -rf "Build/.cache/jdk-17-extract" "$tar"
    [ -x "$jdk/bin/javac" ] || { note "android: the JDK unpack did not produce $jdk/bin/javac"; return 1; }
    export JAVA_HOME="$ROOT/$jdk"
    export PATH="$ROOT/$jdk/bin:$PATH"
    return 0
}

ensure_android_sdk() {
    local -a candidates=()
    [ -n "${FOLAMC_ANDROID_SDK:-}" ] && candidates+=("$FOLAMC_ANDROID_SDK")
    [ -n "${ANDROID_HOME:-}" ] && candidates+=("$ANDROID_HOME")
    [ -n "${ANDROID_SDK_ROOT:-}" ] && candidates+=("$ANDROID_SDK_ROOT")
    candidates+=("${HOME:+$HOME/Android/Sdk}" "/opt/android-sdk" "$ROOT/Build/.cache/android-sdk")

    local sdk=""
    for c in "${candidates[@]:-}"; do
        [ -n "$c" ] || continue
        if [ -d "$c" ]; then
            if _dir_writable "$c"; then
                sdk="$c"
                break
            else
                note "android: ignoring non-writable SDK candidate: $c"
            fi
        fi
    done

    if [ -z "$sdk" ]; then
        sdk="$ROOT/Build/.cache/android-sdk"
        if ! _dir_writable "$sdk"; then
            note "android: no writable SDK location found."
            note "android: set FOLAMC_ANDROID_SDK to a writable SDK directory."
            return 1
        fi
    fi
    mkdir -p "$sdk" || { note "android: could not create SDK dir: $sdk"; return 1; }

    local sdkmgr=""
    for d in "$sdk"/cmdline-tools/latest/bin "$sdk"/cmdline-tools/*/bin; do
        [ -x "$d/sdkmanager" ] && { sdkmgr="$d/sdkmanager"; break; }
    done
    if [ -z "$sdkmgr" ]; then
        if ! _dir_writable "$sdk"; then
            note "android: the SDK at $sdk has no cmdline-tools and is not writable."
            note "android: set FOLAMC_ANDROID_SDK to a writable directory, or install cmdline-tools there manually."
            return 1
        fi

        say "==> android: no Android SDK cmdline-tools — fetching (one-time, ~150 MB)"
        mkdir -p "$sdk/cmdline-tools" "Build/.cache"
        local z="Build/.cache/commandlinetools.zip"
        if ! curl -sSfL -o "$z" \
            "https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip"; then
            note "android: could not download the cmdline-tools — check the network and rerun"
            return 1
        fi
        rm -rf "Build/.cache/cmdline-tools-tmp"
        mkdir -p "Build/.cache/cmdline-tools-tmp"
        if ! extract_zip "$z" "Build/.cache/cmdline-tools-tmp"; then
            note "android: could not unpack the cmdline-tools (needs unzip or python3)"
            return 1
        fi
        rm -rf "$sdk/cmdline-tools/latest"
        mv "Build/.cache/cmdline-tools-tmp/cmdline-tools" "$sdk/cmdline-tools/latest"
        rm -rf "Build/.cache/cmdline-tools-tmp" "$z"
        sdkmgr="$sdk/cmdline-tools/latest/bin/sdkmanager"
        chmod +x "$sdk/cmdline-tools/latest/bin"/* 2>/dev/null || true
    fi

    say "==> android: accepting the Android SDK licenses (if any)"
    set +o pipefail
    yes | "$sdkmgr" --sdk_root="$sdk" --licenses >/dev/null 2>&1 || true
    set -o pipefail

    local -a missing=()
    [ -z "$(ls -1d "$sdk"/build-tools/* 2>/dev/null || true)" ] && missing+=("build-tools;34.0.0")
    [ -z "$(ls -d "$sdk"/platforms/*/android.jar 2>/dev/null || true)" ] && missing+=("platforms;android-34")
    if [ "${#missing[@]}" -gt 0 ]; then
        say "==> android: sdkmanager install ${missing[*]} (one-time, ~120 MB)"
        local log="Build/.cache/sdkmanager-install.log"
        if ! "$sdkmgr" --sdk_root="$sdk" "${missing[@]}" >"$log" 2>&1; then
            tail -20 "$log" >&2
            note "android: the sdkmanager install failed — see the log tail above"
            return 1
        fi
    fi
    ANDROID_SDK_RESOLVED="$sdk"
    ANDROID_SDKMGR="$sdkmgr"
    return 0
}

find_system_ndk() {
    local -a cands=()
    [ -n "${ANDROID_NDK_HOME:-}" ] && cands+=("$ANDROID_NDK_HOME")
    [ -n "${ANDROID_NDK_ROOT:-}" ] && cands+=("$ANDROID_NDK_ROOT")
    [ -d /opt/android-ndk ] && cands+=(/opt/android-ndk)
    for d in /opt/android-ndk-*; do
        [ -d "$d" ] && cands+=("$d")
    done
    [ -d /usr/lib/android-ndk ] && cands+=(/usr/lib/android-ndk)
    [ -d /usr/local/android-ndk ] && cands+=(/usr/local/android-ndk)
    for c in "${cands[@]}"; do
        if [ -d "$c/toolchains/llvm/prebuilt" ]; then
            printf '%s\n' "$c"
            return 0
        fi
    done
    return 1
}

ensure_android_ndk() {
    if [ -n "${FOLAMC_ANDROID_NDK:-}" ] && [ -d "$FOLAMC_ANDROID_NDK" ]; then
        ANDROID_NDK_RESOLVED="$FOLAMC_ANDROID_NDK"; return 0
    fi
    local sys_ndk
    if sys_ndk="$(find_system_ndk)"; then
        say "==> android: using system NDK at $sys_ndk"
        ANDROID_NDK_RESOLVED="$sys_ndk"; return 0
    fi
    # No system NDK — bootstrapping one needs sdkmanager, which needs an
    # SDK (and a JDK for java). Both are reused as-is when present, so
    # only a truly bare machine pays the download.
    ensure_android_jdk || return 1
    ensure_android_sdk || return 1
    local sdk="${ANDROID_SDK_RESOLVED:?}"
    local found; found="$(ls -1d "$sdk"/ndk/* 2>/dev/null | sort -V | tail -1 || true)"
    if [ -n "$found" ]; then ANDROID_NDK_RESOLVED="$found"; return 0; fi

    say "==> android: installing the NDK (one-time, ~600 MB download / ~2 GB disk)"
    local log="Build/.cache/sdkmanager-ndk.log" sdkmgr="${ANDROID_SDKMGR:?}"
    if ! "$sdkmgr" --sdk_root="$sdk" "ndk;27.2.12479018" >"$log" 2>&1; then
        note "android: ndk;27.2.12479018 failed — trying ndk;26.3.11579264"
        if ! "$sdkmgr" --sdk_root="$sdk" "ndk;26.3.11579264" >"$log" 2>&1; then
            tail -20 "$log" >&2
            note "android: the NDK install failed — see the log tail above"
            return 1
        fi
    fi
    found="$(ls -1d "$sdk"/ndk/* 2>/dev/null | sort -V | tail -1 || true)"
    [ -n "$found" ] || { note "android: the NDK install produced no $sdk/ndk/* directory"; return 1; }
    ANDROID_NDK_RESOLVED="$found"
    return 0
}

ensure_android_target() {
    if rustup target list --installed 2>/dev/null | grep -qx "$1"; then
        return 0
    fi
    if ! command -v rustup >/dev/null 2>&1; then
        note "android: rustup was not found on PATH — install Rust through rustup: https://rustup.rs"
        note "android: (a cargo installed without rustup cannot cross-build)"
        note "android: then install the target with:  rustup target add $1"
        return 1
    fi
    say "==> android: installing the missing rustup target: $1"
    if ! rustup target add "$1"; then
        note "android: 'rustup target add $1' failed — check the network and try again."
        note "android: or run it yourself first:  rustup target add $1"
        return 1
    fi
    if ! rustup target list --installed 2>/dev/null | grep -qx "$1"; then
        note "android: the install finished but the target is still missing — rerun:"
        note "android:   rustup target add $1"
        return 1
    fi
}

find_android_clang() {
    local ndk="${FOLAMC_ANDROID_NDK:-}"
    if [ -z "$ndk" ] && [ -n "${ANDROID_NDK_RESOLVED:-}" ]; then
        ndk="$ANDROID_NDK_RESOLVED"
    fi
    if [ -z "$ndk" ]; then
        ndk="$(find_system_ndk 2>/dev/null || true)"
    fi
    if [ -z "$ndk" ] && [ -n "${ANDROID_HOME:-}" ]; then
        for d in "${ANDROID_HOME}"/ndk/*; do
            [ -d "$d" ] && { ndk="$d"; break; }
        done
    fi
    [ -n "$ndk" ] || return 1
    local bin
    bin="$(find "$ndk/toolchains/llvm/prebuilt" -maxdepth 2 -type d -name bin 2>/dev/null | head -1)"
    [ -n "$bin" ] || return 1
    local triple="$1"
    local wrapper
    wrapper="$(find "$bin" -maxdepth 1 -name "$triple*-clang" 2>/dev/null | sort | head -1)"
    # The NDK names its 32-bit wrappers armv7a-linux-androideabi<api>-clang
    # while the rust triple is armv7-linux-androideabi — fall back to the
    # NDK spelling before giving up.
    if [ -z "$wrapper" ]; then
        case "$triple" in
            armv7-*) wrapper="$(find "$bin" -maxdepth 1 \
                        -name "armv7a-${triple#armv7-}*-clang" 2>/dev/null | sort | head -1)" ;;
        esac
    fi
    [ -n "$wrapper" ] || return 1
    printf '%s\n' "$wrapper"
}

# Put the NDK clang where the `cc` crate finds it. rustls' ring runs a
# C build script when cross-building for android and looks for
# `<triple>-clang` (or CC_<triple>); `-Clinker` alone does not reach
# build scripts, so a machine whose PATH lacks the NDK would die with
# "failed to find tool aarch64-linux-android-clang" in cc-rs.
use_ndk_clang_for_rust() {
    local abi="$1"
    local clang
    clang="$(find_android_clang "$abi")"
    [ -n "$clang" ] || return 1
    local bin
    bin="$(dirname "$clang")"
    case ":$PATH:" in
        *":$bin:"*) ;;
        *) export PATH="$bin:$PATH" ;;
    esac
    local triple_up="${abi//-/_}"
    triple_up="${triple_up^^}"
    export "CC_${triple_up}=$clang"
    if [ -x "$bin/llvm-ar" ]; then
        export "AR_${triple_up}=$bin/llvm-ar"
    fi

    # armv7's name gap: the rust triple is armv7-linux-androideabi, the
    # NDK wrapper is armv7a-linux-androideabi<api>-clang, and cc-rs (ring's
    # C build) asks for arm-linux-androideabi-clang — a THIRD spelling no
    # file in the NDK answers to. A tiny shim dir of symlinks bridges the
    # names cc-rs looks up onto the real wrapper; nothing else changes.
    case "$abi" in
        armv7-*)
            local shim="$ROOT/Build/.cache/ndk-shims/armv7"
            rm -rf "$shim"
            mkdir -p "$shim"
            local tool
            for tool in clang clang++; do
                # A tiny exec script, NOT a symlink: the NDK wrapper
                # resolves its neighbour clang and sysroot from ITS OWN
                # $0, so a symlink would drag the resolution into the shim
                # dir and clang would fall back to the host /usr/include.
                printf '#!/usr/bin/env bash\nexec %q "$@"\n' "$clang" \
                    > "$shim/arm-linux-androideabi-$tool"
                chmod +x "$shim/arm-linux-androideabi-$tool"
            done
            for tool in ar ranlib strip; do
                [ -x "$bin/llvm-$tool" ] && ln -sf "$bin/llvm-$tool" \
                    "$shim/arm-linux-androideabi-$tool"
            done
            case ":$PATH:" in
                *":$shim:"*) ;;
                *) export PATH="$shim:$PATH" ;;
            esac
            ;;
    esac
    return 0
}

# Download R8 (the standalone dexer — same codebase as D8, but a version
# that does NOT have the anonymous-inner-class NPE that build-tools 34.0.0's
# bundled d8 hits).
#
# IMPORTANT — two gotchas:
#   1. The jar path is returned on STDOUT (the caller does r8jar="$(ensure_r8)").
#      Any progress message inside this function MUST go to STDERR (use `note`,
#      not `say`) — otherwise it pollutes the returned path and the caller's
#      `java -cp "$r8jar"` becomes a broken multi-line classpath.
#   2. R8 stable releases live on Google Maven (maven.google.com) and the R8
#      CI bucket (storage.googleapis.com/r8-releases). Maven Central does NOT
#      host them — r8-<v>.jar 404s there.
ensure_r8() {
    local jar="Build/.cache/r8/r8-$R8_VERSION.jar"
    if [ -f "$jar" ] && [ -s "$jar" ]; then
        printf '%s\n' "$ROOT/$jar"
        return 0
    fi
    mkdir -p "Build/.cache/r8"

    local -a urls=(
        "https://maven.google.com/com/android/tools/r8/$R8_VERSION/r8-$R8_VERSION.jar"
        "https://storage.googleapis.com/r8-releases/raw/$R8_VERSION/r8lib.jar"
    )

    for url in "${urls[@]}"; do
        # stderr — NOT stdout — see the note above.
        note "android apk: fetching R8 $R8_VERSION from $url"
        if curl -sSfL -o "$jar" "$url"; then
            if [ -s "$jar" ]; then
                printf '%s\n' "$ROOT/$jar"
                return 0
            fi
        fi
        rm -f "$jar"
    done

    note "android apk: could not download R8 $R8_VERSION from Google Maven or the R8 CI bucket"
    return 1
}

# The version the Android packages carry (the .apk's versionName; the
# .aar's file name): FOLAMC_VERSION when set (release builds pass their
# own number in — desktop parity), otherwise the DEFAULT_VERSION constant
# from src/version.rs — the same single source the launcher core compiles
# in (crate::version).
android_version() {
    local ver="${FOLAMC_VERSION:-}"
    [ -n "$ver" ] || ver="$(sed -n 's/^pub const DEFAULT_VERSION: &str = "\(.*\)";$/\1/p' "$ROOT/src/version.rs" | head -n1)"
    [ -n "$ver" ] || ver="0.1.0"
    printf '%s\n' "$ver"
}

# The file name of an Android package: Build/android/FolaMC-<version>-<suffix>.<ext>
#   $1 = extension (apk | aar), $2+ = the rust triples that were built
# The suffix is 'universal' for several ABIs, the one ABI's label for one.
# The nightly version carries a slash (dd.mm.yy/count — 23.12.26/1):
# legal as the manifest's versionName, never in a filename — aapt2's
# `--out Build/android/FolaMC-23.12.26/1-universal.apk` reads the
# prefix as a directory and apksigner dies on the missing file (run
# 51341168550). The installer's name folds the slash to a dash; the
# manifest keeps the real version the launcher UI shows. A Beta build's
# version carries the "beta" word (a space) — folded to a dash the same
# way so the file name never carries a space.
android_package_name() {
    local ext="$1"; shift
    local ver; ver="$(android_version)"
    local suffix="universal"
    [ "$#" -eq 1 ] && suffix="$(android_abi_label "$1")"
    ver="${ver//\//-}"
    ver="${ver// /-}"
    printf 'Build/android/FolaMC-%s-%s.%s\n' "$ver" "$suffix" "$ext"
}

# Stage the apk/ resource tree for aapt2 — the one staging the APK and the
# AAR share: the value XMLs, the launcher UI's vector icons (res/drawable),
# the raw files (the preset skins' XML + PNGs) and the launcher icon's two
# mipmaps from the desktop UI kit.
#   $1 = the res/ directory to fill (recreated)
android_stage_res() {
    local res="$1" apk_src="$ROOT/src/android/apk"
    rm -rf "$res"
    mkdir -p "$res/values" "$res/mipmap-xhdpi" "$res/mipmap-xxxhdpi"
    cp "$apk_src"/res/values/*.xml "$res/values/"
    if [ -d "$apk_src/res/drawable" ]; then
        mkdir -p "$res/drawable"
        cp "$apk_src"/res/drawable/*.xml "$res/drawable/"
    fi
    if [ -d "$apk_src/res/raw" ]; then
        mkdir -p "$res/raw"
        cp "$apk_src"/res/raw/* "$res/raw/"
    fi
    cp "$ROOT/src/lib/ui-kit/src/assets/96/Try2hardx/launcher.png"  "$res/mipmap-xhdpi/launcher.png"
    cp "$ROOT/src/lib/ui-kit/src/assets/256/Try2hardx/launcher.png" "$res/mipmap-xxxhdpi/launcher.png"
}

# javac for the Android sources against the platform jar — plain classes,
# no dexing (the APK dexes them afterwards, the AAR ships them). Release 8
# with -g:none first, then the fallbacks a JDK may need.
#   $1 = label for the messages ("android apk" / "android aar")
#   $2 = platform jar, $3 = classes directory, $4+ = sources
android_javac() {
    local tag="$1" pj="$2" classes="$3"; shift 3
    local compiled=0
    if javac -source 8 -target 8 -bootclasspath "$pj" -g:none -nowarn \
        -d "$classes" "$@"; then compiled=1; fi
    if [ "$compiled" = 0 ]; then
        if javac -source 8 -target 8 -bootclasspath "$pj" -nowarn \
            -d "$classes" "$@"; then compiled=1; fi
    fi
    if [ "$compiled" = 0 ]; then
        if javac -source 11 -target 11 -classpath "$pj" -g:none -nowarn \
            -d "$classes" "$@"; then compiled=1; fi
    fi
    if [ "$compiled" = 0 ]; then
        if javac -source 11 -target 11 -classpath "$pj" -nowarn \
            -d "$classes" "$@"; then compiled=1; fi
    fi
    [ "$compiled" = 1 ] || { note "$tag: javac failed (see the messages above)"; return 1; }
}

build_android() {
    local abi outdir artifacts=()

    # Since the launcher bridge linked launcher-core into the crate, its
    # crypto (rustls' ring) runs C build scripts under
    # `cargo build --target <abi>` too — so the NDK clang is needed for
    # the .a/.rlib artifacts, not only the cdylib. Resolve it up front
    # (a system NDK wins; the bootstrap path pulls the JDK/SDK only when
    # the NDK itself is missing) and hand it to the `cc` crate.
    ensure_android_ndk || return 1

    for abi in $ANDROID_ABIS; do
        if ! ensure_android_target "$abi"; then
            note "android: build failed for $abi (the rustup target is not installed)"
            return 1
        fi
        if ! use_ndk_clang_for_rust "$abi"; then
            note "android: no NDK clang wrapper for $abi — cannot cross-build launcher-core"
            return 1
        fi
        say "==> android: cargo build --target $abi --release (folamc-mobile)"
        if ! (cd src/android/lib/mobile-java && cargo build --target "$abi" --release); then
            note "android: build failed for $abi"
            return 1
        fi
        outdir="Build/android/$abi"
        mkdir -p "$outdir"
        artifacts=()
        [ -f "src/android/lib/mobile-java/target/$abi/release/libfolamc_mobile.a" ] \
            && artifacts+=("src/android/lib/mobile-java/target/$abi/release/libfolamc_mobile.a")
        [ -f "src/android/lib/mobile-java/target/$abi/release/libfolamc_mobile.rlib" ] \
            && artifacts+=("src/android/lib/mobile-java/target/$abi/release/libfolamc_mobile.rlib")
        [ "${#artifacts[@]}" -gt 0 ] || { note "android: no library artifacts for $abi"; return 1; }
        cp "${artifacts[@]}" "$outdir/"
        for f in "${artifacts[@]}"; do say "    -> $outdir/$(basename "$f")"; done
    done

    if [ "${FOLAMC_ANDROID_LIB_ONLY:-0}" = "1" ]; then
        note "android: FOLAMC_ANDROID_LIB_ONLY=1 — stopping after the library artifacts (no APK)"
        return 0
    fi

    ensure_android_jdk || return 1
    ensure_android_sdk || return 1

    local -a so_abis=()
    local clang
    for abi in $ANDROID_ABIS; do
        clang="$(find_android_clang "$abi")"
        if [ -z "$clang" ]; then
            note "android: no NDK clang wrapper for $abi — cannot build the .so the APK embeds"
            return 1
        fi
        say "==> android: cargo rustc --target $abi --release --crate-type cdylib (NDK clang, minSdk 21)"
        if ! (cd src/android/lib/mobile-java \
            && cargo rustc --target "$abi" --release \
                -- --crate-type cdylib "-Clinker=$clang"); then
            note "android: the .so build failed for $abi"
            return 1
        fi
        local so
        so="$(find "src/android/lib/mobile-java/target/$abi/release" -type f \
                -name 'libfolamc_mobile*.so' -exec ls -t {} + 2>/dev/null | head -1)"
        [ -n "$so" ] \
            || { note "android: the cdylib build finished but no .so appeared"; return 1; }
        cp "$so" "Build/android/$abi/libfolamc_mobile.so"
        say "    -> Build/android/$abi/libfolamc_mobile.so"
        so_abis+=("$abi")
        # The .a/.rlib/cdylib intermediates for one ABI run 2-4 GB on disk
        # (the whole launcher-core dependency tree, cross-compiled). Once
        # the .so is copied out they are never read again — drop them when
        # asked (FOLAMC_ANDROID_CLEAN_TARGET=1), which keeps many-ABI
        # builds inside a runner's or a laptop's disk.
        if [ "${FOLAMC_ANDROID_CLEAN_TARGET:-0}" = "1" ]; then
            say "    (cleaning target/$abi — set FOLAMC_ANDROID_CLEAN_TARGET=0 to keep it)"
            rm -rf "src/android/lib/mobile-java/target/$abi"
        fi
    done

    build_android_apk "${so_abis[@]}" || return 1

    if [ "${FOLAMC_ANDROID_AAR:-0}" = "1" ]; then
        build_android_aar "${so_abis[@]}" || return 1
    fi
}

build_android_apk() {
    local -a abis=("$@")
    [ "${#abis[@]}" -gt 0 ] || { note "android apk: no .so artifacts — nothing to package"; return 1; }

    local sdk="${ANDROID_SDK_RESOLVED:?}" bt pj
    bt="$(ls -1d "$sdk"/build-tools/* 2>/dev/null | sort -V | tail -1 || true)"
    pj="$(ls -d "$sdk"/platforms/*/android.jar 2>/dev/null | sort -V | tail -1 || true)"
    [ -n "$bt" ] && [ -n "$pj" ] || { note "android apk: build-tools/platform jar missing — rerun the build"; return 1; }

    local ver; ver="$(android_version)"
    local vcode; vcode="$(date +%y%m%d 2>/dev/null || echo 1)"
    [ "${#vcode}" -eq 6 ] || vcode=1

    local out; out="$(android_package_name apk "${abis[@]}")"

    local apk_src="$ROOT/src/android/apk"
    # MainActivity imports org.fola.folamc.ui.* (the ported launcher UI).
    # If that tree is absent the checkout is stale or partial, and javac
    # would drown the user in "package org.fola.folamc.ui does not exist"
    # noise without saying why. Diagnose it up front instead.
    if [ ! -f "$apk_src/java/org/fola/folamc/ui/FolaApp.java" ]; then
        note "android apk: $apk_src/java/org/fola/folamc/ui/ is missing from this checkout"
        note "android apk: MainActivity imports it — the tree is stale or half-pulled."
        note "android apk: run: git stash && git pull && git stash pop  (or: git checkout origin/main -- src/android)"
        return 1
    fi
    local work="Build/.apk-work"
    local abs="$ROOT/$work"
    rm -rf "$work"
    mkdir -p "$work/gen" "$work/classes" "$work/dex" "$work/jni"
    android_stage_res "$work/res"

    say "==> android apk: aapt2 compile + link (package org.fola.folamc)"
    "$bt/aapt2" compile --dir "$work/res" -o "$work/res.zip" \
        || { note "android apk: aapt2 compile failed"; return 1; }
    "$bt/aapt2" link -o "$work/base.apk" -I "$pj" \
        --manifest "$apk_src/AndroidManifest.xml" \
        --min-sdk-version 21 --target-sdk-version 34 \
        --version-code "$vcode" --version-name "$ver" \
        --java "$work/gen" "$work/res.zip" \
        || { note "android apk: aapt2 link failed"; return 1; }

    say "==> android apk: javac (release 8, -g:none; fallbacks if needed)"
    # The launcher UI lives in subpackages (ui/, ui/dialogs/, ui/settings/)
    # — pick up every Java source under the apk tree, not just the root.
    local -a javasrcs=()
    mapfile -t javasrcs < <(find "$apk_src/java" -name '*.java' | sort)
    javasrcs+=("$work"/gen/org/fola/folamc/R.java)
    local -a javasrcs=()
    mapfile -t javasrcs < <(find "$apk_src/java" -name '*.java' | sort)
    javasrcs+=("$work"/gen/org/fola/folamc/R.java)
    android_javac "android apk" "$pj" "$work/classes" "${javasrcs[@]}" || return 1
    [ -f "$work/classes/org/fola/folamc/MainActivity.class" ] \
        || { note "android apk: javac produced no MainActivity.class"; return 1; }

    local -a classfiles=()
    mapfile -t classfiles < <(find "$work/classes" -name '*.class')
    [ "${#classfiles[@]}" -gt 0 ] || { note "android apk: no .class files produced"; return 1; }

    # d8 — use R8 when available (fixed version), else build-tools d8.
    local d8_ok=0
    local d8log="$work/d8.log"
    : > "$d8log"

    local r8jar=""
    if r8jar="$(ensure_r8)"; then
        say "==> android apk: dexing with R8 $R8_VERSION (D8 via R8 jar)"
        if java -cp "$r8jar" com.android.tools.r8.D8 \
            --release --min-api 21 --lib "$pj" --output "$work/dex" \
            "${classfiles[@]}" 2>"$d8log"; then
            d8_ok=1
        fi
        if [ "$d8_ok" = 0 ]; then
            note "android apk: R8 --release failed — retrying with --debug"
            rm -rf "$work/dex"; mkdir -p "$work/dex"
            if java -cp "$r8jar" com.android.tools.r8.D8 \
                --debug --min-api 21 --lib "$pj" --output "$work/dex" \
                "${classfiles[@]}" 2>>"$d8log"; then
                d8_ok=1
            fi
        fi
    else
        note "android apk: R8 $R8_VERSION not available — falling back to build-tools d8"
    fi

    if [ "$d8_ok" = 0 ]; then
        note "android apk: trying build-tools d8 ($bt)"
        rm -rf "$work/dex"; mkdir -p "$work/dex"
        if "$bt/d8" --release --min-api 21 --lib "$pj" --output "$work/dex" \
            "${classfiles[@]}" 2>>"$d8log"; then
            d8_ok=1
        fi
    fi
    if [ "$d8_ok" = 0 ]; then
        note "android apk: build-tools d8 --release failed — retrying with --debug"
        rm -rf "$work/dex"; mkdir -p "$work/dex"
        if "$bt/d8" --debug --min-api 21 --lib "$pj" --output "$work/dex" \
            "${classfiles[@]}" 2>>"$d8log"; then
            d8_ok=1
        fi
    fi
    if [ "$d8_ok" = 0 ]; then
        local alt
        for alt in "$sdk"/build-tools/*; do
            [ -d "$alt" ] || continue
            [ "$alt" = "$bt" ] && continue
            [ -x "$alt/d8" ] || continue
            note "android apk: retrying d8 from $alt (newer R8)"
            rm -rf "$work/dex"; mkdir -p "$work/dex"
            if "$alt/d8" --release --min-api 21 --lib "$pj" --output "$work/dex" \
                "${classfiles[@]}" 2>>"$d8log"; then
                d8_ok=1; bt="$alt"; break
            fi
        done
    fi

    if [ "$d8_ok" = 0 ]; then
        note "android apk: d8 failed — see $d8log"
        tail -30 "$d8log" >&2 || true
        note "android apk: try setting FOLAMC_R8_VERSION=8.1.56 (or another newer R8)"
        note "android apk: or rewrite the anonymous inner class in"
        note "android apk: src/android/apk/java/org/fola/folamc/MainActivity.java"
        note "android apk: as a named nested class or a lambda."
        return 1
    fi
    [ -f "$work/dex/classes.dex" ] || { note "android apk: d8 produced no classes.dex"; return 1; }

    cp "$work/base.apk" "$work/unsigned.apk"
    zip_add_to_archive "$abs/unsigned.apk" "$work/dex" deflate classes.dex \
        || { note "android apk: could not add classes.dex"; return 1; }
    local abi dir
    for abi in "${abis[@]}"; do
        dir="$(android_abi_dir "$abi")"
        [ -n "$dir" ] || { note "android apk: unknown ABI dir for $abi"; return 1; }
        mkdir -p "$work/jni/lib/$dir"
        cp "Build/android/$abi/libfolamc_mobile.so" "$work/jni/lib/$dir/"
    done
    zip_add_to_archive "$abs/unsigned.apk" "$work/jni" store lib \
        || { note "android apk: could not add the native libraries"; return 1; }

    say "==> android apk: zipalign (page-aligned) + apksigner"
    "$bt/zipalign" -p -f 4096 "$work/unsigned.apk" "$work/aligned.apk" \
        || { note "android apk: zipalign failed"; return 1; }

    local ks="Build/.cache/folamc-debug.keystore"
    if [ ! -f "$ks" ]; then
        mkdir -p "Build/.cache"
        if ! keytool -genkeypair -keystore "$ks" -storetype PKCS12 \
            -storepass folamc -keypass folamc -alias folamc \
            -keyalg RSA -keysize 2048 -validity 10000 \
            -dname "CN=FolaMC Debug, OU=FolaMC, O=Fola-Org" >/dev/null 2>&1; then
            note "android apk: keytool could not generate the sideload keystore"
            return 1
        fi
        say "    -> generated the sideload keystore: $ks (alias/pass: folamc)"
    fi
    "$bt/apksigner" sign --ks "$ks" --ks-key-alias folamc \
        --ks-pass pass:folamc --key-pass pass:folamc \
        --out "$out" "$work/aligned.apk" \
        || { note "android apk: apksigner failed"; return 1; }
    "$bt/apksigner" verify "$out" >/dev/null \
        || { note "android apk: the signature did not verify"; return 1; }

    rm -rf "$work"
    say "    -> $out"
    say "       installer: org.fola.folamc  version: $ver ($vcode)  ABIs: ${abis[*]}"
    say "       install with:  adb install -r $out"
}

# The mobile parts as an Android Archive — the library format a host app
# depends on with `implementation files('FolaMC-<version>-<abi>.aar')`.
# The same sources and the same .so as the APK, packed the way AGP packs
# a library module (see src/android/AAR.md):
#   AndroidManifest.xml  text; package org.fola.folamc + the uses-sdk floor
#                        (the host app's manifest merger merges it in)
#   classes.jar          the Java classes, NOT dexed — the host app dexes
#   R.txt                aapt2's symbol table: the host app generates its
#                        own org.fola.folamc.R from it, with the IDs of ITS
#                        merged resource table
#   res/                 the resources in SOURCE form — the host's aapt2
#                        compiles them (a link output is binary XML with
#                        the values folded into resources.arsc, which no
#                        AAR can carry)
#   jni/<abi>/libfolamc_mobile.so   STORED, one per ABI built
#   proguard.txt, public.txt, META-INF/com/android/build/gradle/aar-metadata.properties
build_android_aar() {
    local -a abis=("$@")
    [ "${#abis[@]}" -gt 0 ] || { note "android aar: no .so artifacts — nothing to package"; return 1; }
    command -v python3 >/dev/null 2>&1 \
        || { note "android aar: python3 is required to pack and verify the .aar (install python3, or build without --aar / FOLAMC_ANDROID_AAR)"; return 1; }

    local sdk="${ANDROID_SDK_RESOLVED:?}" bt pj
    bt="$(ls -1d "$sdk"/build-tools/* 2>/dev/null | sort -V | tail -1 || true)"
    pj="$(ls -d "$sdk"/platforms/*/android.jar 2>/dev/null | sort -V | tail -1 || true)"
    [ -n "$bt" ] && [ -n "$pj" ] || { note "android aar: build-tools/platform jar missing — rerun the build"; return 1; }

    local apk_src="$ROOT/src/android/apk"
    local work="Build/.aar-work"
    rm -rf "$work"
    mkdir -p "$work/gen" "$work/classes" "$work/aar/META-INF/com/android/build/gradle"
    # The staged tree IS the AAR's res/ (source form — see above).
    android_stage_res "$work/aar/res"

    # The library manifest: the source manifest plus the uses-sdk floor. A
    # library carries no versionCode/versionName/targetSdk — the host app
    # sets those.
    python3 - "$apk_src/AndroidManifest.xml" "$work/aar/AndroidManifest.xml" <<'PYAARMANIFEST' || { note "android aar: could not derive the library manifest"; return 1; }
import re, sys
src, dst = sys.argv[1], sys.argv[2]
with open(src, encoding="utf-8") as f:
    text = f.read()
m = re.search(r"<manifest\b[^>]*>", text)
if not m or 'package="org.fola.folamc"' not in m.group(0):
    sys.exit("the manifest at %s has no <manifest package=\"org.fola.folamc\"> tag" % src)
if not re.search(r"<uses-sdk\b", text):
    text = (text[:m.end()]
            + "\n\n    <!-- A library: the floor it runs from. The manifest merger of the"
            + "\n         host app raises its own uses-sdk to it. -->"
            + "\n    <uses-sdk android:minSdkVersion=\"21\" />"
            + text[m.end():])
with open(dst, "w", encoding="utf-8") as f:
    f.write(text)
PYAARMANIFEST

    # The link validates the resources against the platform jar and yields
    # R.java — with non-final ids, so javac keeps field references the R
    # class of the host app answers at runtime — and R.txt. The link's own
    # output is not packed (see above).
    local aapt2="$bt/aapt2"
    say "==> android aar: aapt2 compile + link (library: R.java with non-final ids, R.txt)"
    "$aapt2" compile --dir "$work/aar/res" -o "$work/res.zip" \
        || { note "android aar: aapt2 compile failed"; return 1; }
    "$aapt2" link -o "$work/lib.ap_" -I "$pj" \
        --manifest "$work/aar/AndroidManifest.xml" \
        --min-sdk-version 21 \
        --java "$work/gen" --non-final-ids \
        --output-text-symbols "$work/aar/R.txt" "$work/res.zip" \
        || { note "android aar: aapt2 link failed"; return 1; }
    [ -s "$work/aar/R.txt" ] && [ -f "$work/gen/org/fola/folamc/R.java" ] \
        || { note "android aar: aapt2 link wrote no R.txt / R.java"; return 1; }

    local -a javasrcs=()
    mapfile -t javasrcs < <(find "$apk_src/java" -name '*.java' | sort)
    javasrcs+=("$work"/gen/org/fola/folamc/R.java)
    say "==> android aar: javac (release 8, -g:none; fallbacks if needed) — no dex, the host app dexes classes.jar"
    android_javac "android aar" "$pj" "$work/classes" "${javasrcs[@]}" || return 1
    [ -f "$work/classes/org/fola/folamc/MainActivity.class" ] \
        || { note "android aar: javac produced no MainActivity.class"; return 1; }
    # R was only there to compile against. The host app generates its own
    # org.fola.folamc.R from R.txt with the IDs of its merged table — ours
    # would shadow it with the IDs of this standalone link.
    find "$work/classes/org/fola/folamc" -maxdepth 1 \
        \( -name 'R.class' -o -name 'R$*.class' \) -delete
    jar cf "$work/aar/classes.jar" -C "$work/classes" . \
        || { note "android aar: jar failed"; return 1; }

    local abi dir
    for abi in "${abis[@]}"; do
        dir="$(android_abi_dir "$abi")"
        [ -n "$dir" ] || { note "android aar: unknown ABI dir for $abi"; return 1; }
        mkdir -p "$work/aar/jni/$dir"
        cp "Build/android/$abi/libfolamc_mobile.so" "$work/aar/jni/$dir/"
    done

    cat > "$work/aar/proguard.txt" <<'PROGUARD'
# The JNI entry points (Java_org_fola_folamc_*) are looked up by name, so
# every native method keeps its name, and the two classes the native side
# calls back into are kept whole.
-keepclasseswithmembernames class * {
    native <methods>;
}
-keep class org.fola.folamc.Launcher { *; }
-keep class org.fola.folamc.Engine { *; }
PROGUARD
    : > "$work/aar/public.txt"
    cat > "$work/aar/META-INF/com/android/build/gradle/aar-metadata.properties" <<'AARMETA'
aarFormatVersion=1.0
aarMetadataVersion=1.0
minCompileSdk=21
minCompileSdkExtension=0
AARMETA

    local out; out="$(android_package_name aar "${abis[@]}")"
    rm -f "$out"
    say "==> android aar: packing $out (the .so STORED)"
    zip_add_to_archive "$ROOT/$out" "$work/aar" deflate \
        AndroidManifest.xml classes.jar R.txt proguard.txt public.txt META-INF res \
        || { note "android aar: could not pack the library files"; return 1; }
    zip_add_to_archive "$ROOT/$out" "$work/aar" store jni \
        || { note "android aar: could not add the native libraries"; return 1; }

    # The check build.sh runs on every .aar — scripts/android/verify_aar.py
    # is the same check standalone.
    local -a abi_dirs=()
    for abi in "${abis[@]}"; do abi_dirs+=("$(android_abi_dir "$abi")"); done
    python3 -I "$ROOT/scripts/android/verify_aar.py" "$out" "${abi_dirs[@]}" \
        || { note "android aar: the packed .aar failed its check (the lines above)"; return 1; }

    rm -rf "$work"
    say "    -> $out"
    say "       library org.fola.folamc — a host app depends on it with implementation files('$(basename "$out")')"
    say "       ABIs: ${abis[*]}  (src/android/AAR.md)"
}

# ---------------------------------------------------------------------------
# Run
# ---------------------------------------------------------------------------

if [ "$CLEAN_FLAG" = 1 ]; then
    clean_outputs
fi

pick_targets
choose_android_flags

SKIPPED=()

for target in "${TARGETS[@]}"; do
    case "$target" in
        android)
            build_android || SKIPPED+=("android")
            ;;
        *)
            if build_launcher "$target"; then
                case "$target" in
                    linux)
                        build_appimage || SKIPPED+=("linux appimage")
                        package_linux_zip || SKIPPED+=("linux zip")
                        ;;
                    macos)
                        build_macos_dmg || SKIPPED+=("macos dmg")
                        build_macos_installer_dmg || SKIPPED+=("macos installer dmg")
                        ;;
                esac
            else
                SKIPPED+=("$target")
            fi
            ;;
    esac
done

say ""
say "================ FolaMC build summary ================"
for target in "${TARGETS[@]}"; do
    case "$target" in
        windows|macos)
            if [ -e "Build/$target/bin/$BIN_NAME" ] || [ -e "Build/$target/bin/$BIN_NAME.exe" ]; then
                say "  $target: Build/$target/bin/"
            else
                say "  $target: SKIPPED/FAILED"
            fi
            if [ "$target" = macos ]; then
                if [ -f "Build/macos/folamc.dmg" ]; then
                    say "  dmg:     Build/macos/folamc.dmg (FolaMC.app)"
                else
                    say "  dmg:     SKIPPED/FAILED"
                fi
                if [ -f "Build/macos/$INSTALLER_PREFIX-macos-$ARCH_TAG.dmg" ]; then
                    say "  installer: Build/macos/$INSTALLER_PREFIX-macos-$ARCH_TAG.dmg"
                else
                    say "  installer: SKIPPED/FAILED"
                fi
            fi
            if [ "$target" = windows ] && [ -f "Build/windows/$INSTALLER_PREFIX-win-$ARCH_TAG.exe" ]; then
                say "  installer: Build/windows/$INSTALLER_PREFIX-win-$ARCH_TAG.exe"
            fi
            ;;
        linux)
            if [ -e "Build/linux/bin/$BIN_NAME" ]; then
                say "  linux:   Build/linux/bin/$BIN_NAME"
            else
                say "  linux:   SKIPPED/FAILED"
            fi
            if [ -f "Build/linux/folamc.appimage" ] && [ -f "Build/linux/updater.appimage" ]; then
                say "  appimages: Build/linux/folamc.appimage + updater.appimage"
            else
                say "  appimages: SKIPPED/FAILED"
            fi
            if [ -f "Build/linux/folamc.zip" ]; then
                say "  zip:     Build/linux/folamc.zip (folamc.appimage + updater.appimage — no bin/)"
            else
                say "  zip:     SKIPPED/FAILED"
            fi
            if [ -f "Build/linux/$INSTALLER_PREFIX-linux-$ARCH_TAG.AppImage" ]; then
                say "  installer: Build/linux/$INSTALLER_PREFIX-linux-$ARCH_TAG.AppImage"
            else
                say "  installer: SKIPPED/FAILED"
            fi
            ;;
        android)
            if ls Build/android/FolaMC-*.apk >/dev/null 2>&1; then
                say "  android: $(ls Build/android/FolaMC-*.apk | tr '\n' ' ')"
                say "           installer org.fola.folamc — adb install -r <the .apk>"
            elif ls Build/android/*/*.a >/dev/null 2>&1; then
                say "  android: library artifacts only: $(ls Build/android/*/*.a | tr '\n' ' ')"
                say "           (no .apk — the APK stages failed or FOLAMC_ANDROID_LIB_ONLY=1; rerun without it to pack the installer)"
            else
                say "  android: SKIPPED/FAILED"
            fi
            if ls Build/android/FolaMC-*.aar >/dev/null 2>&1; then
                say "  android library: $(ls Build/android/FolaMC-*.aar | tr '\n' ' ')"
                say "           a host app depends on it with implementation files('<the .aar>') — src/android/AAR.md"
            fi
            ;;
    esac
done

if [ "${#SKIPPED[@]}" -gt 0 ]; then
    note "skipped: ${SKIPPED[*]}"
    exit 1
fi
say "all requested targets built."
