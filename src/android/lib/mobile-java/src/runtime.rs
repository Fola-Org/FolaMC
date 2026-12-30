//! JVM specification for a mobile launch.
//!
//! [`JvmSpec`] is the complete argument set the JNI bridge turns into a
//! `JNI_CreateJavaVM` call. Everything is per-instance, so different
//! Minecraft versions can run with different runtimes, heaps and GCs.

/// A memory size in bytes with a helper for the MiB/GiB units users see in
/// the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemorySize(pub u64);

impl MemorySize {
    pub const fn mib(mib: u64) -> Self {
        Self(mib * 1024 * 1024)
    }

    pub fn as_mib(self) -> u64 {
        self.0 / (1024 * 1024)
    }
}

impl std::fmt::Display for MemorySize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 >= 1024 * 1024 * 1024 && self.0 % (1024 * 1024 * 1024) == 0 {
            write!(f, "{}G", self.0 / (1024 * 1024 * 1024))
        } else {
            write!(f, "{}M", self.as_mib())
        }
    }
}

/// A provisioned runtime plus the instance-facing JVM arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JreRuntime {
    /// Catalog bundle id this runtime came from (`jre21-aarch64`).
    pub bundle_id: String,
    pub version: String,
}

/// Memory model for the JVM: mobile devices have no swap to lean on, so the
/// heap ceiling is a hard safety rail chosen by the user (instance setting).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JvmOptions {
    /// Initial heap (`-Xms`), usually equal to `max_heap`.
    pub initial_heap: MemorySize,
    /// Maximum heap (`-Xmx`).
    pub max_heap: MemorySize,
    /// Garbage collector tag (`"g1"`, `"zgc"`, …) — passed through as the
    /// runtime-appropriate flag set in P5.
    pub gc: String,
    /// Extra `-D` system properties (LWJGL overrides, renderer pick, …).
    pub properties: Vec<(String, String)>,
}

impl Default for JvmOptions {
    fn default() -> Self {
        Self {
            initial_heap: MemorySize::mib(1024),
            max_heap: MemorySize::mib(2048),
            gc: "g1".into(),
            properties: Vec::new(),
        }
    }
}

/// Everything needed to start one instance's JVM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JvmSpec {
    pub runtime: JreRuntime,
    pub options: JvmOptions,
    /// Minecraft jar + library classpath entries (relative or absolute).
    pub classpath: Vec<String>,
    /// Directory containing the LWJGL port natives for this launch.
    pub natives_dir: String,
    /// Directory containing the translation shims (`libgl4es_114.so`,
    /// the ANGLE pair) for this launch — on the loader path and
    /// `java.library.path` beside the natives.
    pub renderers_dir: String,
    /// Minecraft main class (e.g. `net.minecraft.client.main.Main`).
    pub main_class: String,
    /// Game arguments (version json `minecraftArguments` or the modern
    /// argument-template expansion, done by the caller).
    pub game_args: Vec<String>,
    /// Process-environment overrides (`FOLAMC_RENDERER`, `LIBGL_ES`, …)
    /// the bridge `setenv`s before creating the VM.
    pub env: Vec<(String, String)>,
}

impl JvmSpec {
    /// The `-D` properties the renderer/input bridges expect; appended to
    /// the user-visible properties when the bridge starts the JVM.
    pub fn bridge_properties(&self) -> Vec<(String, String)> {
        vec![
            (
                "java.library.path".to_string(),
                [self.natives_dir.as_str(), self.renderers_dir.as_str()]
                    .iter()
                    .filter(|d| !d.is_empty())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(":"),
            ),
            ("org.lwjgl.opengl.libname".to_string(), "libgl4es_114.so".to_string()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_display() {
        assert_eq!(MemorySize::mib(2048).to_string(), "2G");
        assert_eq!(MemorySize::mib(1536).to_string(), "1536M");
    }
}
