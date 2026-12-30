//! Minimal JNI surface — what the Android shell actually calls.
//!
//! The crate stays zero-dependency at P0 (see the plan note in `lib.rs`),
//! so instead of pulling in the `jni` crate the two entry points the APK's
//! [`Engine`] class needs are hand-rolled over the JNI function table —
//! the only JNI call either shim makes is `NewStringUTF` (table index 167).
//!
//! The report itself is pure model data: [`probe_text`] and
//! [`engine_version`] are plain functions, built from the catalog, renderer
//! and JVM models, so they compile and are unit-tested on desktop; only
//! the thin `#[no_mangle]` shims in [`android_exports`] are Android-only.
//!
//! The Java side that binds to these shims is
//! `src/android/apk/java/org/fola/folamc/Engine.java`:
//!
//! ```java
//! public final class Engine {
//!     static { System.loadLibrary("folamc_mobile"); }
//!     public static native String nativeVersion();
//!     public static native String nativeProbe();
//! }
//! ```
//!
//! The standard JNI name mangling for `org.fola.folamc.Engine
//! .nativeVersion` is `Java_org_fola_folamc_Engine_nativeVersion` — keep
//! the package/class names in sync if either side moves.

use crate::catalog::JavaFeatureLevel;
use crate::render::RendererBackend;
use crate::runtime::JvmOptions;

/// The probe's version line: the crate version plus its phase, e.g.
/// `0.1.0 (P0 pipeline model)`.
pub fn engine_version() -> String {
    format!("{} (P0 pipeline model)", env!("CARGO_PKG_VERSION"))
}

/// Game versions the probe samples, one per Java feature level: the oldest
/// widely-pinned release, the newest 1.20-line release, and a current one.
const PROBE_GAME_VERSIONS: [&str; 3] = ["1.7.10", "1.20.4", "1.21"];

/// One multi-line report of what the engine model knows today. The APK's
/// `MainActivity` shows this as its landing screen: it proves the native
/// library is loaded and callable (the JNI shims are real), and it states
/// the runtime catalog mapping, the renderer set and the default JVM
/// configuration the P1+ implementation will honour.
pub fn probe_text() -> String {
    let mut out = String::new();

    out.push_str("FolaMC mobile Java engine\n");
    out.push_str(&format!("engine: {}\n", engine_version()));
    out.push_str(&format!("device arch: {}\n", std::env::consts::ARCH));
    out.push_str("phase: in-process JVM host (bridge.rs) + launch pipeline (game.rs)\n\n");

    out.push_str("runtime catalog (MC -> JRE bundle):\n");
    for game in PROBE_GAME_VERSIONS {
        let level = JavaFeatureLevel::for_game_version(game);
        out.push_str(&format!(
            "  {} -> {}\n",
            game,
            level.default_bundle_id()
        ));
    }
    out.push('\n');

    out.push_str("renderers:\n");
    for backend in [
        RendererBackend::Gl4Es,
        RendererBackend::Angle,
        RendererBackend::Zink,
    ] {
        out.push_str(&format!(
            "  {:?} — {} ({}..)\n",
            backend,
            backend.library_name(),
            match backend {
                RendererBackend::Gl4Es => "GLES2",
                RendererBackend::Angle => "GLES3",
                RendererBackend::Zink => "Vulkan",
            }
        ));
    }
    out.push('\n');

    let options = JvmOptions::default();
    out.push_str("jvm defaults:\n");
    out.push_str(&format!("  heap: {} / {}\n", options.initial_heap, options.max_heap));
    out.push_str(&format!("  gc: {}\n", options.gc));

    out
}

/// Android-only: the two JNI shims behind `org.fola.folamc.Engine`.
///
/// Hand-rolled over the JNI function table: `*env` is a pointer to a
/// struct whose first field points at the `JNINativeInterface` table; slot
/// 167 of that table is `NewStringUTF(JNIEnv*, const char*)`. Strings are
/// cut at the first interior NUL (a C string cannot carry one) and the
/// report builder is panic-caught — a panic across FFI is UB.
#[cfg(target_os = "android")]
mod android_exports {
    use super::probe_text;
    use std::ffi::CString;
    use std::os::raw::{c_char, c_void};
    use std::panic::{catch_unwind, AssertUnwindSafe};

    // Opaque JNI handles.
    type JNIEnv = *mut c_void; // JNIEnv*
    type JClass = *mut c_void;
    type JString = *mut c_void;

    /// `JNINativeInterface` slot of `NewStringUTF`.
    const NEW_STRING_UTF: usize = 167;

    /// Wrap `text` as a `java.lang.String` through the hand-rolled table.
    ///
    /// # Safety
    /// `env` must be a valid `JNIEnv*` handed to us by the VM.
    unsafe fn new_string_utf(env: JNIEnv, text: &str) -> JString {
        let cut = text.find('\0').unwrap_or(text.len());
        let c = match CString::new(&text[..cut]) {
            Ok(c) => c,
            Err(_) => return std::ptr::null_mut(), // unreachable after the cut
        };
        // env -> struct { const JNINativeInterface* functions; ... }
        let table = *(env as *mut *const c_void);
        // The table is an array of function pointers; read slot 167.
        let fptr = *(table as *const *const c_void).add(NEW_STRING_UTF);
        let new_string_utf: unsafe extern "C" fn(JNIEnv, *const c_char) -> JString =
            unsafe { std::mem::transmute(fptr) };
        new_string_utf(env, c.as_ptr())
    }

    /// `Engine.nativeVersion()` — one line, e.g. `0.1.0 (P0 pipeline model)`.
    #[no_mangle]
    pub extern "C" fn Java_org_fola_folamc_Engine_nativeVersion(
        env: JNIEnv,
        _class: JClass,
    ) -> JString {
        let text = catch_unwind(AssertUnwindSafe(super::engine_version))
            .unwrap_or_else(|_| "engine version unavailable".to_string());
        unsafe { new_string_utf(env, &text) }
    }

    /// `Engine.nativeProbe()` — the full [`probe_text`] report.
    #[no_mangle]
    pub extern "C" fn Java_org_fola_folamc_Engine_nativeProbe(
        env: JNIEnv,
        _class: JClass,
    ) -> JString {
        let text = catch_unwind(AssertUnwindSafe(probe_text))
            .unwrap_or_else(|_| "engine probe failed".to_string());
        unsafe { new_string_utf(env, &text) }
    }
}

#[cfg(test)]
mod tests {
    use super::{engine_version, probe_text};
    use crate::catalog::JavaFeatureLevel;

    #[test]
    fn version_names_the_phase() {
        let v = engine_version();
        assert!(v.starts_with(env!("CARGO_PKG_VERSION")), "got: {v}");
        assert!(v.contains("P0"), "the phase must be stated, got: {v}");
    }

    #[test]
    fn probe_covers_catalog_renderers_and_jvm() {
        let p = probe_text();
        // Catalog: one line per Java feature level's bundle id.
        for id in [
            JavaFeatureLevel::Java8.default_bundle_id(),
            JavaFeatureLevel::Java17.default_bundle_id(),
            JavaFeatureLevel::Java21.default_bundle_id(),
        ] {
            assert!(p.contains(id), "probe must name {id}");
        }
        // Renderers: all three translation libraries.
        for lib in ["libgl4es_114.so", "libGLESv2_angle.so", "libzink.so"] {
            assert!(p.contains(lib), "probe must name {lib}");
        }
        // JVM defaults: the default heap and the default GC.
        assert!(p.contains("2G"), "probe must state the default max heap");
        assert!(p.contains("g1"), "probe must state the default GC");
        // And no interior NUL — the shim turns this into a C string.
        assert!(!p.contains('\0'));
    }
}
