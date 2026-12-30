# Android (`src/android/`)

The repository's Android side has two parts:

| Piece | What it is | Output |
| --- | --- | --- |
| `lib/mobile-java/` | the `folamc-mobile` crate: the mobile Java engine + the launcher bridge — it links `launcher-core` (the exact launcher logic the desktop app uses) and serves it over JNI | `libfolamc_mobile.{a,so,rlib}` |
| `apk/` | the full launcher app: splash → login → engine select → the six tabs (Home, **Instances**, Discover, Skins, Gallery, Servers), settings, dialogs — framework-only (no Gradle, no AndroidX), UI sized by device | the installable `FolaMC-<version>-<abi>.apk` |

The same sources also pack as an Android library for a host app,
`FolaMC-<version>-<abi>.aar` (`FOLAMC_ANDROID_AAR=1` or `--aar`) — see
[`AAR.md`](AAR.md).

Picking target `3` in `build.sh` produces the **signed .apk installer**:

```bash
FOLAMC_TARGETS=3 ./build.sh
# -> Build/android/FolaMC-0.1.0_1a-arm64.apk  (org.fola.folamc, adb install -r …)

# Several ABIs in one universal APK:
FOLAMC_ANDROID_ABIS="aarch64-linux-android armv7-linux-androideabi" \
FOLAMC_TARGETS=3 ./build.sh

# The library-only flow (CI — no APK, no javac/aapt2; cross-building
# launcher-core's crypto still needs the NDK, which the script resolves):
FOLAMC_ANDROID_LIB_ONLY=1 FOLAMC_TARGETS=3 ./build.sh
# -> Build/android/<abi>/libfolamc_mobile.{a,rlib}
```

## How the APK is built

1. **Rust** — the crate ships the `.a`/`.rlib` library artifacts with plain
   cargo (the rustup target is verified, never silently installed; a
   missing target prints the exact
   `rustup target add aarch64-linux-android` fix instead of dying with
   E0463).
2. **Toolchain, bootstrapped once** — on a bare machine the script
   downloads what is missing into `Build/.cache/` (~2 GB, one time): a
   Temurin 17 JDK (no `javac` found), the Android SDK cmdline-tools with
   `build-tools;34.0.0` + `platforms;android-34`, and an NDK. An existing
   `ANDROID_HOME` / `ANDROID_SDK_ROOT` / `FOLAMC_ANDROID_SDK` is reused
   as-is, and `FOLAMC_ANDROID_NDK` points at a specific NDK if you have
   one.
3. **`.so`** — `cargo rustc -- --crate-type cdylib` links the shared
   library through the NDK's **lowest-API** clang wrapper
   (`aarch64-linux-android21-clang`), so the library loads from minSdk 21
   up — the highest-API wrapper would silently have excluded almost every
   device.
4. **Pack** — `aapt2 compile/link` the `apk/` tree against the platform
   jar (versionCode from the date, versionName from `src/version.rs` —
   `DEFAULT_VERSION`, the same source the launcher core compiles in;
   `FOLAMC_VERSION` overrides it, desktop parity),
   `javac` + `d8` (`--min-api 21`) every Java class under `apk/java`
   (including the `ui/` subpackages), add `classes.dex` and the `.so`
   (STORED) under `lib/<abi>/`, `zipalign -p` (page-aligned, required by
   `extractNativeLibs="false"`), then sign with `apksigner` using the
   generated sideload keystore `Build/.cache/folamc-debug.keystore`
   (alias/password `folamc`) and verify.

If the checkout is stale or half-pulled and
`apk/java/org/fola/folamc/ui/` is missing, the pack step fails
immediately with the recovery commands
(`git stash && git pull && git stash pop`) instead of a wall of
`package org.fola.folamc.ui does not exist` javac errors.

The launcher icon comes from `src/lib/assets/{96,256}/…`; the nine preset
skins ship from `src/lib/assets/skins/` through `res/raw/` (no binary
duplicates in `src/android/`); the Material-style icon set lives in
`apk/res/drawable/` as aapt2 vector XMLs.

## Checking locally

Two scripts check the Android sources without the full build (no SDK
bootstrap, no packaging; each prints one `OK` line or the errors):

```bash
scripts/android/check_java.sh .     # aapt2 + javac of every apk/ source  -> "java OK"
scripts/android/check_rust.sh .     # cargo check of folamc-mobile for aarch64-linux-android -> "rust OK"
```

`check_java.sh` finds `javac` through `JAVA_HOME` and `aapt2` /
`android.jar` through `ANDROID_HOME` (or `ANDROID_SDK_ROOT` /
`FOLAMC_ANDROID_SDK`); `AAPT2` and `ANDROID_JAR` override the two.
`check_rust.sh` takes the NDK from `FOLAMC_ANDROID_NDK` /
`ANDROID_NDK_HOME` (else the system NDKs `build.sh` knows), wires the
NDK's clang in exactly as `build.sh` does, and runs the pure-Rust bridge
crate's tests once `lib/glbridge/` exists.

## The launcher app (P1)

The app is the Android re-housing of the desktop launcher — **the launcher
logic is not duplicated**: `launcher-core` (settings.json, the `folamc`
Users account store, instances, the catalog caches, the Microsoft/Ely.By
auth flows) is compiled into `libfolamc_mobile.so` and served to the
Java UI over the `Launcher` JNI bridge (JSON in/out, blocking calls on
worker threads). The desktop reads and writes the exact same files.

Screens, mirroring `src/ui/root.rs` and the Java client:

| Screen | What it does |
| --- | --- |
| Splash | the icon pop + content slide (the desktop timings), auto-advance |
| Login | the two-page Microsoft card (Welcome → device-code, the purple identity), device-code polling over JNI, "Not now", Continue-as |
| Mode select | the Rust vs Java engine cards (the desktop colors), stacked on phones |
| Main | topbar (account chip + status dot + dropdown, Move-to-Rust, settings, exit) + the six destinations |
| Home | hero + create-instance split action, the mobile-engine card (the P0 probe as a status line), the "Your instances" row (grouped instances included; a plain card tap opens the details view), the animated 11-shape background (`home_bg.rs` ported, same xorshift seed) |
| Instances | one section per group folder (collapsible headers, persisted order + collapse through `instances-layout.json`) + the bottom "No group" section, the tile grid flowing with the device, Create group, tile/group long-press menus (Move to group, reorder, delete — the touch stand-in for the desktop's pointer drag), and a plain tile click opening the **instance details view**: Prepare while unprepared / Play once prepared, the per-type content tabs (Vanilla: Content/Screenshots/Resourcepacks/World/Console; Modded: Mods/…+Shaderpacks), per-entry delete, "Add more…" (category-aware Browse + Import from file…, never overwriting — `name (2).ext`), and the Console tail of that instance's own `logs/latest.log` |
| Discover | Modrinth/CurseForge chips, category tabs, 180 ms-debounced search, the five sort options, view sizes, recycled cards with real Install → instances |
| Skins | the `skin3d.rs` renderer ported to Canvas — same box model/UVs/winding/shading/painter's order — drag-rotate, pinch-zoom, 4 s idle turntable; nine presets + PNG picker |
| Gallery / Servers | the desktop placeholder copy |
| Settings | all three nav groups and eleven sections, bound to settings.json with instant save: accounts (Microsoft device-code / Ely.By / premium-gated offline), live Material themes, launch settings, advanced switches, Resources (real storage scan + cache clear), **Java installation = the JavaManager surface** (the managed installs under `folamc/JavaManager/`, Install Java… with the Mojang / Azul / Adoptium picker, Refresh sources, uninstall) + **the Android JVM runtimes** (the bionic OpenJDK levels under `folamc/engine/jres/` the mobile engine launches with — jre-8/17/21/25, install with progress, uninstall), Java options (memory switches + sliders, PermGen, window, args), Mobile options + the eight Zalith renderers, Troubleshooting (re-fetch, re-scan, repair, system info) |
| GameActivity | the game host: the surface slot the renderer draws into, the session console (the captured stdout tail), the status pill (runtime · renderer fallback) and Stop — opened by the details page's Play after `gameLaunch` resolves the instance, the account and the engine content |

**Size by device** — `DeviceProfile` re-derives on every configuration
change: phones get a bottom navigation bar + FAB; tablets (`sw ≥ 600dp`)
get the desktop's navigation rail + master-detail Settings; `sw ≥ 840dp`
widens content columns. Landscape phones keep the bottom bar for thumb
reach.

## The JNI surface

`apk/java/…/Launcher.java` binds `Java_org_fola_folamc_Launcher_*`
(hand-rolled in `lib/mobile-java/src/launcher_exports.rs` — one
`#[no_mangle]` panic-guarded shim per Java declaration, over the same
raw JNI table as `jni.rs`, no `jni` crate): settings get/apply, account
state/switch/sign-out/refresh, the
device-code flow (start + one-shot poll), Ely.By + offline sign-in,
instance tiles/create-in-group/import, the instances layout
(groups, collapse, reorder), the preparing pipelines (start + polled
status — the "Preparing …" steps), the Java picker + JavaManager
(sources, recommended offers, install with progress, uninstall, the
per-instance `java_path`), the instance details scans (content,
screenshots, worlds, console tail) with the never-overwrite import and
per-entry delete, the catalog surface (state, versions, loaders,
fetch-all, search, items, the shared icon cache), client jars, storage
scan, cache clear, folder repair, the java-runtime note, and the game
flow: `gameLaunch(rel)` / `gameStatus()` / `gameLogTail(n)` /
`gameStop()` / `gameSetSurface(handle)` plus the engine's runtime
bundles (`engineBundles`, `engineInstallStart`/`Status`, `engineUninstall`).

## Running Minecraft: the engine pipeline (P2/P5, 2026-12-22)

The Play flow resolves the instance's `<instancename>.json` profile
and the account exactly like the desktop, then lands on the engine:

1. **Content** (`launcher-core/java/engine.rs`): the bionic OpenJDK
   bundle the game version needs (jre-8 ≤ 1.16, jre-17 through 1.20.4,
   jre-21 for 1.20.5+, jre-25 for snapshots), the patched LWJGL 3.3.3
   component and the gl4es renderer shims — each pinned to its
   published source by SHA-256 (ZalithLauncher2's in-repo runtimes and
   LWJGL jars, the nerion bionic LWJGL natives, the gl4es/ANGLE pair),
   downloaded, digest-verified, xz-unpacked (the pure-Rust container
   decoder in `engine_xz.rs`) into `folamc/engine/` and registered in
   `bundles.json`. `ensure_launch_content_blocking` installs whatever
   is missing — Play on a fresh install fetches ~45 MiB for the JRE +
   LWJGL, then never again.
2. **The spec** (`mobile-java/game.rs`): the classpath is the 12
   patched LWJGL jars (their GLFW/OpenGL surface is the host bridge —
   it must shadow the game's stock LWJGL), the client jar and every
   jar under the profile's LWJGL root; the args are the desktop's
   shape with absolute paths; the JVM options carry `os.name=Linux`,
   `os.arch`, `java.home`, the renderer's `libname`, the heap from
   Settings ▸ Mobile and the renderer env (`FOLAMC_RENDERER`,
   `LIBGL_ES`, the user's KEY=VALUE lines).
3. **The host** (`mobile-java/bridge.rs`): stdout/stderr redirect into
   the instance's `logs/engine.log` (what the GameActivity console
   streams), `dlopen` the runtime's `libjvm.so`, `JNI_CreateJavaVM`,
   `FindClass(main).main(String[])` — in-process, the mobile-hosting model.

**What runs today** — the JVM boots, Fabric/Knot initialises mods, the
game runs its headless startup; the game stops at window creation with
a clear console error because the **graphics bridge** (the
the GLFW host natives + EGL surface the patched LWJGL
expects from its host) is the engine's next phase. The honest exit
limitation of the in-process model is documented in `bridge.rs`:
`System.exit` (in-game quit, Stop) ends the app process with the game;
Android restarts the launcher through the task stack.
The engine probe (`Engine.nativeVersion/nativeProbe`) lives on as the
Home engine card. The launcher version the topbar shows — and the APK's
versionName — both come from `src/version.rs` (`DEFAULT_VERSION`, the
exact file the desktop compiles), so mobile and desktop can never
disagree.
