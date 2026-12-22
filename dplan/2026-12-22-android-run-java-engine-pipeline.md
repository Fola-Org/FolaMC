# Android runs Java — the engine content pipeline, the in-process JVM host and the Play flow

Date: 2026-12-22. Commit series: **nightly-8** (main, one commit per
completed launcher part, per the session commit rule). Baseline before
this session: `b42988e` (the full-window Instances fix), desktop and
mobile `cargo check`/`cargo test` green, the uitest harness broken (see
part 0).

## The prompt

> Can you make android be able run java — search for android in this
> project — and port feature to android, make android be able to run
> Minecraft java.

## What "running Java on Android" means here (the research)

The repository already carries the launcher side of Android
(`src/android/apk`, the Java app; `src/android/lib/mobile-java`, the
engine crate) and the engine plan of 17.12.26 names the model after
PojavLauncher: **Android apps cannot `exec()` downloaded binaries, so
the JVM is hosted in-process — `dlopen` a bionic OpenJDK build's
`libjvm.so`, `JNI_CreateJavaVM`, run `main`.** What was missing was
everything between the Play button and that call:

1. **No bionic runtimes.** The JavaManager offers Mojang / Azul /
   Adoptium — glibc desktop-Linux trees. Their binaries and `.so`
   natives `DT_NEEDED` versioned glibc SONAMEs (`libc.so.6`,
   `libpthread.so.0`) that bionic does not export; nothing there can
   run on Android.
2. **No unpacker.** The Android JVM builds ship as `.tar.xz`; the
   launcher's extractor handles `.zip` / `.tar.gz` only.
3. **No launch pipeline.** The engine's `bridge.rs` was the P0 trait
   stub; `game.rs` did not exist; the Play button reported "the launch
   pipeline lands with the engine".
4. **No surface.** No game activity, no session console, no way to
   stop, and no place in Settings showing what the engine runs on.

Where the pinned artifacts come from (all GPL-compatible, all
SHA-256-pinned by this session):

| Piece | Source | Why |
| --- | --- | --- |
| `jre-8` / `17` / `21` / `25` | `ZalithLauncher/ZalithLauncher2` `runtimes/<id>/{universal,bin-<arch>}.tar.xz`, pinned by tree `8b4ce446…` | The Android OpenJDK builds the Pojav-launcher family ships: bionic-linked, with `lib/<arch>/server/libjvm.so`. |
| LWJGL 3.3.3 jars | the same tree's `app_runtime/lwjgl/3.3.3/` | The patched LWJGL: its GLFW/OpenGL surface is the *host bridge* — it must shadow the game's stock LWJGL jars on the classpath. |
| LWJGL bionic natives | `feeldev12/nerion-android-lwjgl-build` release `lwjgl-3.3.3-android` (built from `AngelAuraMC/lwjgl3`'s Android CI recipe, with `.sha256` sidecars) | Maven Central's `natives-linux-arm64` is glibc-linked; these are the bionic `liblwjgl.so` / `liblwjgl_opengl.so` / `liblwjgl_stb.so` / `liblwjgl_tinyfd.so` / `liblwjgl_nanovg.so` / `libfreetype.so`. |
| Renderer shims | the Zalith tree's `jniLibs/<abi>/` | `libgl4es_114.so` (the default `opengles2` renderer) + the ANGLE pair, the same builds its APK ships. |

## The parts (one commit each)

### 0. uitest-harness-restore — the harness the acceptance criteria need

`render.sh` runs `gen_r.py`, which was never committed (the blanket
`*.py` ignore rule swallowed it), the checked-in R.java was stale, and
two shims lagged the app — javac failed before a single screen
rendered. Restored the generator (un-ignored it), regenerated R,
closed the `isAttachedToWindow` / `decodeResource` gaps.

### 1. engine-runtime-content — launcher-core `java/engine.rs` + `engine_xz.rs`

- `engine_xz.rs`: a single-stream `.xz` decoder over pure-Rust
  `lzma-rust` — stream header, block headers (with or without the
  optional size fields; the LZMA2 end marker plus a counted stream
  position drives block boundaries), index + footer walk, concatenated
  streams. Presented as one continuous `io::Read` the existing ustar
  extractor consumes. The real 9.5 MiB `jre-8` bundle decodes with the
  exact SHA-256 python-lzma computes.
- `engine.rs`: the pinned catalog (four JRE levels × arm64/arm32, the
  12 patched jars, the six natives per ABI, the renderer shims — every
  one SHA-256-verified before unpack), the `folamc/engine/` layout, the
  version→runtime mapping (1.16→8, 1.17→17, 1.20.5+→21),
  install/uninstall with progress, the disk-truth `bundles.json`
  registry, and `ensure_launch_content_blocking` — the Play flow's gate.
- `javamanager`: `download_archive` + the ustar extractor opened to
  `pub(crate)`.

### 2. game-launch-pipeline — mobile-java `game.rs` + the real `bridge.rs`

- `game.rs`: the desktop launch flow re-housed — the same profile file,
  the same account chain, the same argument order and main-class
  mapping (`launch::main_class_for` opened to pub), plus the Android
  surface: the patched LWJGL prepended to the classpath, absolute
  `--gameDir` (no process chdir), `os.name=Linux` + `os.arch`, the
  renderer table (the eight Zalith ids → the shipped gl4es shim,
  unshipped families fall back with a console notice), the
  `KEY=VALUE` renderer_env overrides, the heap from Settings ▸ Mobile.
  The one-game session registry (phase, log tail, fallback note) the UI
  polls; `gameLaunch` / `gameStop`; the Settings-facing bundle list +
  runtime installer with progress.
- `bridge.rs`: the Android host — stdout/stderr redirect into the
  instance's `logs/engine.log`, `setenv` the renderer family +
  `LD_LIBRARY_PATH`, `dlopen` `libjvm.so`, `JNI_CreateJavaVM` over the
  hand-rolled JNI table, `FindClass(main)` → `main(String[])` until the
  game exits. `host_stop` = `System.exit(0)` through the VM. The
  **honest limitation**, documented at the module head: a
  JNI-embedded VM has no launcher to return to — `System.exit` runs
  the hooks and ends the app process (the pre-exit-hook Pojav family
  behaviour; the dedicated exit hook lands with the graphics bridge).
  The desktop gets a `HostStub` answering the trait with the
  documented Android-only error so the contract is testable.

### 3. game-play-surface — the JNI exports, GameActivity, Settings

- `launcher_exports.rs`: nine shims (38 total) — gameLaunch,
  gameStatus, gameLogTail, gameStop, gameSetSurface, engineBundles,
  engineInstallStart/Status, engineUninstall.
- `GameActivity` (manifest-registered, landscape): the status row, the
  `SurfaceView` slot (the renderer's hand-off point), the session
  console (600 ms poll of the captured stdout), Stop.
- `InstanceDetailsView`: Play runs the real flow — `gameLaunch` on a
  worker, the error envelope inline, GameActivity opened on success.
- Settings ▸ Java: the "Android JVM runtimes" block (install with
  progress, uninstall, the needed-for labels).
- Harness: Surface/SurfaceHolder/SurfaceView shims, Intent string
  extras + the (Context, Class) ctor, Activity startActivity/getIntent,
  and the fixture Launcher's game + engine answers.

## What runs today, honestly

Everything up to the window: the JVM boots in-process, the profile and
account chain resolves, the classpath loads (Fabric/Knot boots and
initialises mods — visible in the session console), and the game runs
its headless startup. The **graphics bridge is the next phase**: the
patched LWJGL's GLFW stub expects a `libpojavexec`-style host surface
(nglfw callback natives + the EGL function table) which this session
does not ship — the game stops at window creation with a clear
`UnsatisfiedLinkError` in the console instead of a mystery crash. The
surface, the input plumbing and the renderer shims are all provisioned
and named in the spec; the GL bridge is the engine's next session.

## Verification (the plan's acceptance gates)

- `cargo check` + `cargo test` for launcher-core and mobile-java stay
  green on the host: **74 + 27 tests**.
- The real-bundle test decodes the pinned `jre-8` universal tarball
  with python-lzma's exact digest (network-gated, skips offline).
- `javac` compiles all 106 harness+app sources clean;
  `scripts/uitest/render.sh` renders all 90 pages across the three
  sizes — including the Settings Java page with the new runtimes
  block.
- The catalog's digests pin the *exact* pinned-tree bytes; bumping
  `ZALITH_TREE` means re-verifying every digest (tests check form,
  provenance, mapping and coverage).
