#!/usr/bin/env bash
# FolaMC build script (Linux / macOS / WSL hosts).
#
# Prompts for the targets to build:
#
#   Build for (0 Windows, 1 Linux, 2 MacOS)
#   > 0 1 3
#
# e.g. `0 1 2` builds every target except macOS.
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
#   ./build.sh --targets "0 1 2"
#   ./build.sh --choose-flags              # interactive menu for optional flags
#   ./build.sh --help
#
# Non-interactive use (env vars still work):
#
#   FOLAMC_TARGETS="0 1 3" ./build.sh
#
# Requirements: Rust (rustup), plus for cross-builds from Linux the
# mingw toolchain (apt install mingw-w64).
#

set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"

BIN_NAME=folamc
CRATE_BIN=folamc
OS_NAMES=(windows linux macos)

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
  -t, --targets "0 1 2"       Targets to build (0 Windows, 1 Linux, 2 MacOS)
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
      --no-appimage           Linux: skip the AppImage step
      --clean                 Remove Build output directories before building
      --choose-flags          Interactively choose optional flags
  -h, --help                   Show this help

Environment variables (still supported):
  FOLAMC_TARGETS              Same as --targets
  FOLAMC_ARCH_TAG             Same as --arch-tag
  FOLAMC_R8_VERSION           R8 version to download (default: 8.1.56)
  FOLAMC_VERSION              Same as --version (a standalone "beta" word
                              makes a Beta build)
  FOLAMC_VERID                Same as --verid (a plain number)
EOF
}

TARGETS_ARG=""
ARCH_TAG_ARG=""
VERSION_ARG=""
VERID_ARG=""
NO_APPIMAGE_FLAG=0
CLEAN_FLAG=0
CHOOSE_FLAGS=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        -t|--targets)
            [ $# -ge 2 ] || fail "--targets requires a value"
            TARGETS_ARG="$2"; shift 2 ;;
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
if [ -n "$ARCH_TAG_ARG" ]; then export FOLAMC_ARCH_TAG="$ARCH_TAG_ARG"; fi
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

clean_outputs() {
    say "==> clean: removing previous build outputs (keeping caches)"
    rm -rf Build/windows Build/linux Build/macos \
           Build/.appimage Build/.linux-zip
}

# ---------------------------------------------------------------------------
# Target picker
# ---------------------------------------------------------------------------

pick_targets() {
    local answer token
    if [ -n "${FOLAMC_TARGETS:-}" ]; then
        answer="$FOLAMC_TARGETS"
    elif [ -n "${DAYZMC_TARGETS:-}" ]; then
        # The launcher's old name; FOLAMC_TARGETS above is the real one.
        answer="$DAYZMC_TARGETS"
        say "NOTE: DAYZMC_TARGETS is deprecated — set FOLAMC_TARGETS instead."
    elif [ -t 0 ]; then
        say "FolaMC build"
        say ""
        say "Build for (0 Windows, 1 Linux, 2 MacOS)"
        read -r -p "> " answer || fail "no input"
    else
        fail "no targets given — run ./build.sh in a terminal, or set FOLAMC_TARGETS (e.g. '0 1 3')"
    fi

    TARGETS=()
    for token in $(echo "$answer" | tr ',' ' '); do
        case "$token" in
            0|1|2)
                local name="${OS_NAMES[$token]}"
                local dup=0
                local t
                for t in "${TARGETS[@]:-}"; do [ "$t" = "$name" ] && dup=1; done
                [ "$dup" = 0 ] && TARGETS+=("$name")
                ;;
            *) fail "unknown target '$token' (use numbers 0-2, e.g. '0 1 2')" ;;
        esac
    done
    [ "${#TARGETS[@]}" -gt 0 ] || fail "nothing selected"
}

launcher_bin_path() {
    if [ -n "$1" ]; then echo "target/$1/release/$CRATE_BIN"; else echo "target/release/$CRATE_BIN"; fi
}

build_launcher() {
    local os="$1" triple=""
    # The desktop release is a family, not one file: the launcher
    # (folamc), the updater helper (folamc-updater) and the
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

    local icon="src/lib/ui-kit/src/assets/512/folaico/1.png"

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
    local out="$1" icon_src="src/lib/ui-kit/src/assets/512/folaico/1.png"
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

_dir_writable() {
    local d="$1"
    while [ -n "$d" ] && [ ! -e "$d" ]; do d="$(dirname "$d")"; done
    [ -n "$d" ] && [ -d "$d" ] && [ -w "$d" ]
}
