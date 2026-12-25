//! DayzMC mobile Java engine — runs the JVM (Minecraft: Java Edition) on
//! Android devices.
//!
//! Plan: `dplan/2026-12-17-mobile-java-engine.md`. Engine scaffold: P0;
//! launcher bridge (29-2): P1.
//!
//! The crate models the whole mobile-Java pipeline so the desktop launcher
//! and the Android shell can share it:
//!
//! 1. [`catalog`] — which Java runtime an instance needs (MC version →
//!    feature level → JRE bundle id);
//! 2. [`provision`] — where bundles live on disk and how they are verified;
//! 3. [`runtime`] — the JVM specification (memory, GC, properties);
//! 4. [`bridge`] — the JNI surface that creates the JVM in-process and hands
//!    it the Android surface;
//! 5. [`render`] — the graphics translation backend (gl4es / ANGLE / Zink);
//! 6. [`input`] — touch/key/gamepad events and virtual control profiles;
//! 7. [`jni`] — the two exported entry points the Android shell actually
//!    calls (`org.fola.folamc.Engine`), plus the probe report they serve;
//! 8. [`launcher_jni`] — the launcher surface (`org.fola.folamc.Launcher`):
//!    settings, accounts, auth, instances and the catalog, served from the
//!    shared `launcher-core` crate over JSON;
//! 9. [`launcher_exports`] — the 70 Android-only `#[no_mangle]` shims that
//!    bind `org.fola.folamc.Launcher` to the `launcher_jni` helpers —
//!    without them every launcher call died with `UnsatisfiedLinkError`.
//!
//! P0 was a pure model crate (no I/O, no FFI). P1 keeps the engine model
//! and adds the launcher bridge: `launcher-core` brings reqwest/tokio
//! (rustls) so the Android app runs exactly the same launcher code as
//! the desktop.

pub mod bridge;
pub mod catalog;
pub mod game;
pub mod input;
pub mod jni;
pub mod launcher_jni;
pub mod provision;
pub mod render;
pub mod runtime;

/// The launcher's own version, from the **exact file** the desktop crate
/// compiles (`src/version.rs`), included by path so the two can never
/// drift: `version::version()` resolves the compile-time bake first (the
/// workflow's Version String), then the runtime override, then
/// `DEFAULT_VERSION` — identical chain to the desktop.
#[path = "../../../../version.rs"]
pub mod version;

// The JNI shims need bionic's symbols; the pure helpers above build and
// are unit-tested on every host.
#[cfg(target_os = "android")]
pub mod launcher_exports;

pub use bridge::{BridgeError, JniBridge, SurfaceHandle};
pub use catalog::{CatalogEntry, JavaFeatureLevel, RuntimeCatalog};
pub use input::{ControlButton, ControlProfile, InputBridge, InputEvent, InputKind};
pub use jni::{engine_version, probe_text};
pub use provision::{BundleLayout, Checksum, ProvisionError};
pub use render::{RendererBackend, RendererChoice, RendererSupport};
pub use runtime::{JvmOptions, JvmSpec, JreRuntime, MemorySize};
