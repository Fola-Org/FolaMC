# Prior art — mobile Java launchers

Research notes backing `dplan/2026-12-17-mobile-java-engine.md`. Updated as
the plan progresses.

## PojavLauncher (GPL-3.0, PojavLauncherTeam)

The reference Android launcher for Minecraft: Java Edition. What we take
from its architecture:

| Problem | PojavLauncher's approach | FolaMC engine equivalent |
|---|---|---|
| No JVM on Android | Prebuilt OpenJDK-based runtimes (`jre8`, `jre17`, `jre21`) per MC era | `catalog.rs` — version → feature level → bundle id |
| Can't exec binaries | Creates the JVM in-process via `JNI_CreateJavaVM` from bundled `libjvm.so` | `bridge.rs` — `JniBridge::start(spec, surface)` |
| Desktop GL vs mobile GLES | Translator libraries: gl4es (GLES2), ANGLE paths for 1.17+, Zink-on-Vulkan for modern devices | `render.rs` — backend enum + per-device recommendation |
| No GLFW windowing | Maintained Android natives for LWJGL; windows become surfaces, touch becomes input events | `bridge.rs` surface handle + `input.rs` event bridge |
| Touch controls | Configurable virtual controls + virtual mouse + gamepad support | `input.rs` — `ControlProfile` per instance |
| Low device memory | Tunable `-Xmx`, per-instance JVM args, GC choice | `runtime.rs` — `JvmOptions` |

Licensing: PojavLauncher is GPL-3.0, as is FolaMC — compatible if we ever
vendor pieces, but the plan treats it as reference + optional dependency,
with attribution.

## Fold Craft Launcher (FCL)

Popular PojavLauncher fork. Additional lessons: ship a real runtime manager
(download/verify/delete per version) and a visual control editor early;
users consider them core features, not extras.

## Boardwalk (historic)

The original experiment that ran old Minecraft on Android with a bundled
JVM and a GL shim. Lesson: one JVM never covers all versions — per-version
runtime selection is a hard requirement from day one (hence the catalog
splits by Java feature level).

## Desktop parity note

The desktop launcher runs the JVM as a child process; the mobile engine
hosts it in-process. Both must share instance formats
(`launcher/java/instances/*/instance.json`), which is why the spec types
live in a dependency-free crate both sides can consume.
