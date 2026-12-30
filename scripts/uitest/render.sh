#!/usr/bin/env bash
# Compile the UI harness (shim + real app sources + fixtures) and render
# every launcher screen at three device sizes into Build/uitest/.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
UITEST="$ROOT/scripts/uitest"
WORK="$UITEST/.work"
OUT="$ROOT/Build/uitest"

# The harness needs a full JDK (javac); fall back to a local Temurin.
if command -v javac > /dev/null 2>&1; then
    JAVAC=javac
elif [ -x /home/z/jdk/bin/javac ]; then
    JAVAC=/home/z/jdk/bin/javac
else
    echo "no javac found" >&2
    exit 1
fi

rm -rf "$WORK" "$OUT"
mkdir -p "$WORK/shim" "$WORK/app" "$WORK/render"

python3 "$UITEST/gen_r.py"

# 1. shim + fixtures + harness R
find "$UITEST/src" -name '*.java' ! -name 'Render.java' > "$WORK/shim-sources.txt"
# 2. the app sources, minus the native bridge (fixtures answer instead)
#    and the game shell (GameActivity/GameInput live on the native engine;
#    the GameActivity fixture supplies the class token the details view
#    builds its launch intent against)
find "$ROOT/src/android/apk/java" -name '*.java' \
    ! -name 'Launcher.java' ! -name 'Engine.java' \
    ! -name 'GameActivity.java' ! -name 'GameInput.java' > "$WORK/app-sources.txt"

cat "$WORK/shim-sources.txt" "$WORK/app-sources.txt" > "$WORK/all-sources.txt"
echo "$UITEST/src/Render.java" >> "$WORK/all-sources.txt"

"$JAVAC" -d "$WORK/render" -encoding UTF-8 -nowarn \
    @"$WORK/all-sources.txt" 2> "$WORK/javac.log" || {
    echo "javac failed — first 60 errors:"
    head -60 "$WORK/javac.log"
    exit 1
}

java -cp "$WORK/render" -Duser.dir="$ROOT" Render
