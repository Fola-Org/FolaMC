#!/usr/bin/env bash
# Local check of the Android Java sources — no full build, no NDK, no .so:
# the apk/ resources are staged and linked the way build.sh's APK target
# does (aapt2 compile + link, which also generates the R class) and every
# Java source under src/android/apk/java is compiled against android.jar
# with plain javac. Mirrors build.sh's aapt2/javac steps; nothing is dexed
# or packed.
#
# Usage: check_java.sh <repo-root>
#
# Tools, in the order they are looked up:
#   javac              JAVA_HOME/bin/javac, else javac on PATH
#   aapt2, android.jar the SDK under FOLAMC_ANDROID_SDK, ANDROID_HOME or
#                      ANDROID_SDK_ROOT (the first that exists):
#                      build-tools/<newest>/aapt2 and
#                      platforms/android-<newest>/android.jar — or the
#                      files AAPT2 and ANDROID_JAR point at (either one
#                      alone overrides its half)
#
# Prints "java OK: …" and exits 0, or prints the javac errors and exits 1.
# A missing tool is reported together with the variable that fixes it.
set -euo pipefail

fail() { printf 'error: %s\n' "$*" >&2; exit 1; }
missing() { printf 'error: %s\n       %s\n' "$1" "$2" >&2; exit 1; }

ROOT="${1:-}"
[ -n "$ROOT" ] || fail "usage: check_java.sh <repo-root>"
APK_SRC="$ROOT/src/android/apk"
[ -f "$APK_SRC/AndroidManifest.xml" ] && [ -d "$APK_SRC/java" ] \
    || fail "$APK_SRC is not the apk/ tree of a FolaMC checkout — pass the repository root"

# ── javac ──────────────────────────────────────────────────────────────
if [ -n "${JAVA_HOME:-}" ] && [ -x "$JAVA_HOME/bin/javac" ]; then
    JAVAC="$JAVA_HOME/bin/javac"
elif command -v javac >/dev/null 2>&1; then
    JAVAC="$(command -v javac)"
else
    missing "no javac found" "set JAVA_HOME to a JDK (e.g. /usr/lib/jvm/java-17-openjdk), or put javac on PATH"
fi

# ── aapt2 + android.jar ────────────────────────────────────────────────
AAPT2="${AAPT2:-}"
JAR="${ANDROID_JAR:-}"
if [ -z "$AAPT2" ] || [ -z "$JAR" ]; then
    sdk=""
    for candidate in "${FOLAMC_ANDROID_SDK:-}" "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}"; do
        if [ -n "$candidate" ] && [ -d "$candidate" ]; then sdk="$candidate"; break; fi
    done
    if [ -z "$sdk" ]; then
        missing "no Android SDK found" "set ANDROID_HOME (or ANDROID_SDK_ROOT / FOLAMC_ANDROID_SDK) to an SDK with build-tools/ and platforms/ — build.sh bootstraps one under Build/.cache/android-sdk — or set AAPT2=<aapt2> and ANDROID_JAR=<android.jar>"
    fi
    [ -n "$AAPT2" ] || AAPT2="$(ls -1d "$sdk"/build-tools/*/aapt2 2>/dev/null | sort -V | tail -1 || true)"
    [ -n "$JAR" ] || JAR="$(ls -1d "$sdk"/platforms/*/android.jar 2>/dev/null | sort -V | tail -1 || true)"
    [ -n "$AAPT2" ] || missing "no aapt2 under $sdk/build-tools/" "install a build-tools package with sdkmanager, or set AAPT2=<path to aapt2>"
    [ -n "$JAR" ] || missing "no android.jar under $sdk/platforms/" "install a platform with sdkmanager, or set ANDROID_JAR=<path to android.jar>"
fi

# ── Stage the resources exactly as build.sh does ───────────────────────
WORK="$(mktemp -d "${TMPDIR:-/tmp}/folamc-java-check.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/res/values" "$WORK/res/mipmap-xhdpi" "$WORK/res/mipmap-xxxhdpi" \
         "$WORK/gen" "$WORK/classes"
cp "$APK_SRC/res/values/"*.xml "$WORK/res/values/"
if [ -d "$APK_SRC/res/drawable" ]; then
    mkdir -p "$WORK/res/drawable"
    cp "$APK_SRC"/res/drawable/*.xml "$WORK/res/drawable/"
fi
if [ -d "$APK_SRC/res/raw" ]; then
    mkdir -p "$WORK/res/raw"
    cp "$APK_SRC"/res/raw/* "$WORK/res/raw/"
fi
cp "$ROOT/src/lib/ui-kit/src/assets/96/Try2hardx/launcher.png"  "$WORK/res/mipmap-xhdpi/launcher.png"
cp "$ROOT/src/lib/ui-kit/src/assets/256/Try2hardx/launcher.png" "$WORK/res/mipmap-xxxhdpi/launcher.png"

"$AAPT2" compile --dir "$WORK/res" -o "$WORK/res.zip" || fail "aapt2 compile failed (see the messages above)"
"$AAPT2" link -o "$WORK/base.apk" -I "$JAR" \
    --manifest "$APK_SRC/AndroidManifest.xml" \
    --min-sdk-version 21 --target-sdk-version 34 --version-code 1 --version-name check \
    --java "$WORK/gen" "$WORK/res.zip" || fail "aapt2 link failed (see the messages above)"

# ── javac: every source + the generated R, with build.sh's fallbacks ───
mapfile -t SRCS < <(find "$APK_SRC/java" -name '*.java' | sort)
SRCS+=("$WORK/gen/org/fola/folamc/R.java")
log="$WORK/javac.log"
compiled=0
if "$JAVAC" -source 8 -target 8 -bootclasspath "$JAR" -g:none -nowarn \
        -d "$WORK/classes" "${SRCS[@]}" >"$log" 2>&1; then compiled=1; fi
if [ "$compiled" = 0 ] && "$JAVAC" -source 8 -target 8 -bootclasspath "$JAR" -nowarn \
        -d "$WORK/classes" "${SRCS[@]}" >"$log" 2>&1; then compiled=1; fi
if [ "$compiled" = 0 ] && "$JAVAC" -source 11 -target 11 -classpath "$JAR" -g:none -nowarn \
        -d "$WORK/classes" "${SRCS[@]}" >"$log" 2>&1; then compiled=1; fi
if [ "$compiled" = 0 ] && "$JAVAC" -source 11 -target 11 -classpath "$JAR" -nowarn \
        -d "$WORK/classes" "${SRCS[@]}" >"$log" 2>&1; then compiled=1; fi
if [ "$compiled" = 0 ]; then
    echo "java FAILED (${#SRCS[@]} sources):"
    grep -E 'error:' "$log" | head -40 || true
    exit 1
fi

classes="$(find "$WORK/classes" -name '*.class' | wc -l | tr -d ' ')"
echo "java OK: ${#SRCS[@]} sources, $classes classes; resources linked (aapt2 + R.java)"
