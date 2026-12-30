//! Graphics translation backends.
//!
//! Minecraft's LWJGL renderer speaks desktop OpenGL; Android exposes only
//! GLES 2/3 or Vulkan. As the established mobile launchers do, the engine ships translation
//! libraries inside each runtime bundle and picks one per device.

/// Available renderer backends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RendererBackend {
    /// OpenGL → GLES2 translation (older Minecraft pipelines).
    Gl4Es,
    /// GLES3-based path for 1.17+ (ANGLE).
    Angle,
    /// OpenGL-on-Vulkan (Zink), with device-specific Vulkan drivers
    /// (e.g. Turnip on Adreno).
    Zink,
}

impl RendererBackend {
    /// File name of the translation library inside the engine's
    /// `renderers/<abi>/` directory — the names the provisioned catalog
    /// ships (`launcher_core::java::engine::RENDERER_LIBS`).
    pub fn library_name(self) -> &'static str {
        match self {
            Self::Gl4Es => "libgl4es_114.so",
            // The GL half of the pair; its EGL companion `libEGL_angle.so`
            // is loaded beside it (see `angle_egl_library_name`).
            Self::Angle => "libGLESv2_angle.so",
            Self::Zink => "libzink.so",
        }
    }

    /// The EGL library the ANGLE pair loads next to its GLES library.
    pub fn angle_egl_library_name(self) -> Option<&'static str> {
        match self {
            Self::Angle => Some("libEGL_angle.so"),
            _ => None,
        }
    }
}

/// What a device can run (queried via Vulkan capabilities + SoC allowlists
/// in P3/P6).
#[derive(Clone, Debug, Default)]
pub struct RendererSupport {
    pub gl4es: bool,
    pub angle: bool,
    pub zink: bool,
}

impl RendererSupport {
    /// The backend we would pick today, or `None` when nothing works.
    pub fn recommended(&self) -> Option<RendererBackend> {
        // Prefer Zink (best 1.17+ compatibility on modern SoCs), then
        // ANGLE, then gl4es as the universal fallback — the catalog ships
        // gl4es and the ANGLE pair today.
        if self.zink {
            Some(RendererBackend::Zink)
        } else if self.angle {
            Some(RendererBackend::Angle)
        } else if self.gl4es {
            Some(RendererBackend::Gl4Es)
        } else {
            None
        }
    }
}

/// A concrete renderer selection for a launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RendererChoice {
    pub backend: RendererBackend,
    /// Driver library override (Zink device drivers), if any.
    pub driver: Option<String>,
}
