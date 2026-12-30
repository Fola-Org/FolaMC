//! EGL window hosting for the mobile Java engine.
//!
//! The engine's game draws through a translation library (gl4es) that
//! speaks to EGL itself, but *somebody* has to own the EGL display, the
//! window surface backed by the Android window and the context the game
//! thread makes current — on a desktop that somebody is GLFW. This module
//! is that somebody: it loads `libEGL.so` at run time (no link-time
//! dependency, so the crate builds anywhere), picks a config, creates the
//! surface for an `ANativeWindow*`, and keeps the context alive across
//! surface loss (the window going away when the activity pauses) and
//! surface rebuilds (a new window arriving).
//!
//! Every type here is plain data plus C function pointers, so the state
//! machine is unit-tested on the host with a fake function table.

#![allow(non_camel_case_types, non_snake_case)]

use std::ffi::CString;
use std::os::raw::c_void;
use std::sync::Mutex;

pub mod native_window;

// ---------------------------------------------------------------------------
// EGL constants (EGL 1.4 / 1.5)
// ---------------------------------------------------------------------------

pub const EGL_SUCCESS: i32 = 0x3000;
pub const EGL_BAD_ALLOC: i32 = 0x3003;
pub const EGL_BAD_NATIVE_WINDOW: i32 = 0x300b;
pub const EGL_BAD_SURFACE: i32 = 0x300d;
pub const EGL_CONTEXT_LOST: i32 = 0x300e;
pub const EGL_ALPHA_SIZE: i32 = 0x3021;
pub const EGL_BLUE_SIZE: i32 = 0x3022;
pub const EGL_GREEN_SIZE: i32 = 0x3023;
pub const EGL_RED_SIZE: i32 = 0x3024;
pub const EGL_DEPTH_SIZE: i32 = 0x3025;
pub const EGL_STENCIL_SIZE: i32 = 0x3026;
pub const EGL_SURFACE_TYPE: i32 = 0x3033;
pub const EGL_NONE: i32 = 0x3038;
pub const EGL_RENDERABLE_TYPE: i32 = 0x3040;
pub const EGL_HEIGHT: i32 = 0x3056;
pub const EGL_WIDTH: i32 = 0x3057;
pub const EGL_RENDER_BUFFER: i32 = 0x3086;
pub const EGL_BACK_BUFFER: i32 = 0x3084;
pub const EGL_OPENGL_ES_API: u32 = 0x30a0;
pub const EGL_NATIVE_VISUAL_ID: i32 = 0x302e;
pub const EGL_CONTEXT_CLIENT_VERSION: i32 = 0x3098;
pub const EGL_WINDOW_BIT: i32 = 0x0004;
pub const EGL_OPENGL_ES2_BIT: i32 = 0x0004;
pub const EGL_OPENGL_ES3_BIT: i32 = 0x0040;
pub const EGL_DEFAULT_DISPLAY: EGLDisplay = 0 as EGLDisplay;
pub const EGL_NO_DISPLAY: EGLDisplay = 0 as EGLDisplay;
pub const EGL_NO_CONTEXT: EGLContext = 0 as EGLContext;
pub const EGL_NO_SURFACE: EGLSurface = 0 as EGLSurface;

pub type EGLDisplay = *mut c_void;
pub type EGLConfig = *mut c_void;
pub type EGLSurface = *mut c_void;
pub type EGLContext = *mut c_void;
pub type EGLNativeWindowType = *mut c_void;
pub type EGLBoolean = u32;
pub type EGLint = i32;

// ---------------------------------------------------------------------------
// The function table
// ---------------------------------------------------------------------------

macro_rules! egl_fns {
    ($(fn $name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?;)*) => {
        /// Every EGL entry point the bridge calls, resolved once by
        /// [`Egl::load`]. Raw C function pointers: the table is `Copy`
        /// so a fake one can be installed in tests.
        #[derive(Clone, Copy)]
        #[allow(non_snake_case)]
        pub struct Egl {
            $(pub $name: unsafe extern "C" fn($($ty),*) $(-> $ret)?,)*
        }

        impl Egl {
            /// Resolve every entry point from `handle` (a `dlopen` handle
            /// for libEGL). The first missing symbol names itself.
            pub unsafe fn load(handle: *mut c_void) -> Result<Egl, String> {
                let mut missing = Vec::new();
                $(let $name = Self::sym(handle, stringify!($name), &mut missing);)*
                if !missing.is_empty() {
                    return Err(format!("libEGL is missing {}", missing.join(", ")));
                }
                Ok(Egl {
                    $($name: unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($ty),*) $(-> $ret)?>($name) },)*
                })
            }

            unsafe fn sym(handle: *mut c_void, name: &str, missing: &mut Vec<String>) -> *mut c_void {
                let c = CString::new(name).expect("EGL symbol names are C strings");
                let ptr = native_window::dlsym(handle, c.as_ptr());
                if ptr.is_null() {
                    missing.push(name.to_string());
                }
                ptr
            }
        }
    };
}

egl_fns! {
    fn eglGetDisplay(display: EGLDisplay) -> EGLDisplay;
    fn eglInitialize(display: EGLDisplay, major: *mut EGLint, minor: *mut EGLint) -> EGLBoolean;
    fn eglTerminate(display: EGLDisplay) -> EGLBoolean;
    fn eglGetError() -> EGLint;
    fn eglBindAPI(api: u32) -> EGLBoolean;
    fn eglChooseConfig(display: EGLDisplay, attribs: *const EGLint, configs: *mut EGLConfig, size: EGLint, num_config: *mut EGLint) -> EGLBoolean;
    fn eglGetConfigAttrib(display: EGLDisplay, config: EGLConfig, attribute: EGLint, value: *mut EGLint) -> EGLBoolean;
    fn eglCreateWindowSurface(display: EGLDisplay, config: EGLConfig, window: EGLNativeWindowType, attribs: *const EGLint) -> EGLSurface;
    fn eglDestroySurface(display: EGLDisplay, surface: EGLSurface) -> EGLBoolean;
    fn eglCreateContext(display: EGLDisplay, config: EGLConfig, share: EGLContext, attribs: *const EGLint) -> EGLContext;
    fn eglDestroyContext(display: EGLDisplay, context: EGLContext) -> EGLBoolean;
    fn eglMakeCurrent(display: EGLDisplay, draw: EGLSurface, read: EGLSurface, context: EGLContext) -> EGLBoolean;
    fn eglGetCurrentContext() -> EGLContext;
    fn eglSwapBuffers(display: EGLDisplay, surface: EGLSurface) -> EGLBoolean;
    fn eglSwapInterval(display: EGLDisplay, interval: EGLint) -> EGLBoolean;
    fn eglQuerySurface(display: EGLDisplay, surface: EGLSurface, attribute: EGLint, value: *mut EGLint) -> EGLBoolean;
}

// ---------------------------------------------------------------------------
// Config requests
// ---------------------------------------------------------------------------

/// One configuration request, tried in order by [`choose_config`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigRequest {
    pub gles_version: i32,
    pub depth: i32,
    pub alpha: i32,
}

/// The requests the bridge tries, most demanding first: an ES3 context
/// with a 24-bit depth buffer, then ES2 with depth, then without.
pub const CONFIG_REQUESTS: [ConfigRequest; 4] = [
    ConfigRequest { gles_version: 3, depth: 24, alpha: 0 },
    ConfigRequest { gles_version: 2, depth: 24, alpha: 0 },
    ConfigRequest { gles_version: 2, depth: 16, alpha: 0 },
    ConfigRequest { gles_version: 2, depth: 0, alpha: 0 },
];

/// The attribute list `eglChooseConfig` is given for `req`, terminated
/// with `EGL_NONE`.
pub fn config_attribs(req: ConfigRequest) -> Vec<EGLint> {
    let renderable = if req.gles_version >= 3 { EGL_OPENGL_ES3_BIT } else { EGL_OPENGL_ES2_BIT };
    vec![
        EGL_RED_SIZE, 8,
        EGL_GREEN_SIZE, 8,
        EGL_BLUE_SIZE, 8,
        EGL_ALPHA_SIZE, req.alpha,
        EGL_DEPTH_SIZE, req.depth,
        EGL_STENCIL_SIZE, 0,
        EGL_RENDERABLE_TYPE, renderable,
        EGL_SURFACE_TYPE, EGL_WINDOW_BIT,
        EGL_NONE,
    ]
}

/// Context attributes for a GLES `version` context.
pub fn context_attribs(version: i32) -> Vec<EGLint> {
    vec![EGL_CONTEXT_CLIENT_VERSION, version, EGL_NONE]
}

// ---------------------------------------------------------------------------
// The display host
// ---------------------------------------------------------------------------

/// What went wrong while hosting the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EglError {
    /// `libEGL.so` could not be loaded (`dlerror` text).
    Load(String),
    /// The display could not be initialised (the EGL error code).
    Initialize(i32),
    /// No config matched any request (the last EGL error code).
    NoConfig(i32),
    /// The surface could not be created (the EGL error code).
    Surface(i32),
    /// The context could not be created (the EGL error code).
    Context(i32),
    /// `eglMakeCurrent` refused (the EGL error code).
    MakeCurrent(i32),
    /// The native window library or an entry point is missing.
    NativeWindow(String),
    /// No window has been handed to the host yet.
    NoWindow,
}

impl std::fmt::Display for EglError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Load(e) => write!(f, "cannot load libEGL: {e}"),
            Self::Initialize(c) => write!(f, "eglInitialize failed (EGL error 0x{c:04x})"),
            Self::NoConfig(c) => write!(f, "no EGL config matches (EGL error 0x{c:04x})"),
            Self::Surface(c) => write!(f, "eglCreateWindowSurface failed (EGL error 0x{c:04x})"),
            Self::Context(c) => write!(f, "eglCreateContext failed (EGL error 0x{c:04x})"),
            Self::MakeCurrent(c) => write!(f, "eglMakeCurrent failed (EGL error 0x{c:04x})"),
            Self::NativeWindow(e) => write!(f, "native window: {e}"),
            Self::NoWindow => write!(f, "no window has been handed to the host"),
        }
    }
}

impl std::error::Error for EglError {}

/// The chosen config plus what it was chosen for.
#[derive(Clone, Copy, Debug)]
pub struct ChosenConfig {
    pub config: EGLConfig,
    pub request: ConfigRequest,
    /// The Android pixel format the window must use for this config
    /// (`EGL_NATIVE_VISUAL_ID`).
    pub visual_id: EGLint,
    /// The depth bits the config actually has.
    pub depth_bits: EGLint,
}

/// One hosted display: the EGL display, its function table and the
/// config every surface will use.
// The handles are plain EGL pointers used from one thread at a time
// behind the host's lock.
unsafe impl Send for Display {}
pub struct Display {
    egl: Egl,
    display: EGLDisplay,
    chosen: Option<ChosenConfig>,
}

impl Display {
    /// Load `libEGL.so` and initialise the default display for GLES.
    pub fn open() -> Result<Display, EglError> {
        let handle = native_window::dlopen_egl().map_err(EglError::Load)?;
        // SAFETY: the handle comes from a successful dlopen of libEGL.
        let egl = unsafe { Egl::load(handle) }.map_err(EglError::Load)?;
        Display::with_egl(egl)
    }

    /// Initialise the default display through a caller-supplied table
    /// (tests install a fake one here).
    pub fn with_egl(egl: Egl) -> Result<Display, EglError> {
        // SAFETY: every call goes through `egl` with the arguments EGL
        // documents; the display pointer is EGL's own.
        unsafe {
            let display = (egl.eglGetDisplay)(EGL_DEFAULT_DISPLAY);
            if display == EGL_NO_DISPLAY {
                return Err(EglError::Initialize((egl.eglGetError)()));
            }
            let mut major = 0;
            let mut minor = 0;
            if (egl.eglInitialize)(display, &mut major, &mut minor) == 0 {
                return Err(EglError::Initialize((egl.eglGetError)()));
            }
            // The game speaks OpenGL ES.
            (egl.eglBindAPI)(EGL_OPENGL_ES_API);
            Ok(Display { egl, display, chosen: None })
        }
    }

    /// The EGL display handle.
    pub fn handle(&self) -> EGLDisplay {
        self.display
    }

    /// The config picked by [`choose_config`], if it ran.
    pub fn config(&self) -> Option<ChosenConfig> {
        self.chosen
    }

    /// Pick a config: the first of [`CONFIG_REQUESTS`] EGL has one for.
    /// Idempotent — the second call returns the first choice.
    pub fn choose_config(&mut self) -> Result<ChosenConfig, EglError> {
        if let Some(c) = self.chosen {
            return Ok(c);
        }
        let mut last_error = EGL_SUCCESS;
        // SAFETY: the attribute lists are NUL-free, EGL_NONE-terminated
        // stacks of EGLints, and the output slots outlive the calls.
        for req in CONFIG_REQUESTS {
            let attribs = config_attribs(req);
            let mut config: EGLConfig = std::ptr::null_mut();
            let mut count = 0;
            let ok = unsafe {
                (self.egl.eglChooseConfig)(self.display, attribs.as_ptr(), &mut config, 1, &mut count)
            };
            last_error = unsafe { (self.egl.eglGetError)() };
            if ok != 0 && count > 0 && !config.is_null() {
                let mut visual_id = 0;
                let mut depth = 0;
                unsafe {
                    (self.egl.eglGetConfigAttrib)(self.display, config, EGL_NATIVE_VISUAL_ID, &mut visual_id);
                    (self.egl.eglGetConfigAttrib)(self.display, config, EGL_DEPTH_SIZE, &mut depth);
                }
                let chosen = ChosenConfig { config, request: req, visual_id, depth_bits: depth };
                self.chosen = Some(chosen);
                return Ok(chosen);
            }
        }
        Err(EglError::NoConfig(last_error))
    }

    /// Create the window surface for `window`, sizing the window's buffers
    /// to the config's pixel format first.
    pub fn create_surface(&self, window: EGLNativeWindowType) -> Result<EGLSurface, EglError> {
        let chosen = self.chosen.ok_or(EglError::NoConfig(EGL_SUCCESS))?;
        native_window::set_buffers_geometry(window, 0, 0, chosen.visual_id)
            .map_err(EglError::NativeWindow)?;
        // SAFETY: the window pointer is the host's live ANativeWindow and
        // the attribute list is a terminated stack array.
        let attribs = [EGL_RENDER_BUFFER, EGL_BACK_BUFFER, EGL_NONE];
        let surface = unsafe {
            (self.egl.eglCreateWindowSurface)(self.display, chosen.config, window, attribs.as_ptr())
        };
        if surface == EGL_NO_SURFACE {
            return Err(EglError::Surface(unsafe { (self.egl.eglGetError)() }));
        }
        Ok(surface)
    }

    /// Create a GLES context for the chosen config, sharing `share` (or
    /// none). The version follows the config's request.
    pub fn create_context(&self, share: EGLContext) -> Result<EGLContext, EglError> {
        let chosen = self.chosen.ok_or(EglError::NoConfig(EGL_SUCCESS))?;
        let mut last_error = EGL_SUCCESS;
        // Try the config's own version first, then plain ES2.
        for version in [chosen.request.gles_version, 2] {
            let attribs = context_attribs(version);
            // SAFETY: terminated attribute list, EGL's own handles.
            let context = unsafe {
                (self.egl.eglCreateContext)(self.display, chosen.config, share, attribs.as_ptr())
            };
            if context != EGL_NO_CONTEXT {
                return Ok(context);
            }
            last_error = unsafe { (self.egl.eglGetError)() };
        }
        Err(EglError::Context(last_error))
    }

    /// Make `surface` and `context` current on the calling thread.
    pub fn make_current(&self, surface: EGLSurface, context: EGLContext) -> Result<(), EglError> {
        // SAFETY: handles the bridge created.
        if unsafe { (self.egl.eglMakeCurrent)(self.display, surface, surface, context) } == 0 {
            return Err(EglError::MakeCurrent(unsafe { (self.egl.eglGetError)() }));
        }
        Ok(())
    }

    /// Release the calling thread's current context (nothing current).
    pub fn release_thread(&self) {
        // SAFETY: EGL_NO_* is the documented "unbind" argument.
        unsafe { (self.egl.eglMakeCurrent)(self.display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT) };
    }

    /// Swap `surface`. `Err` carries the EGL error so the caller can tell
    /// a lost surface (`EGL_BAD_SURFACE`, `EGL_BAD_NATIVE_WINDOW`) from a
    /// lost context.
    pub fn swap_buffers(&self, surface: EGLSurface) -> Result<(), i32> {
        // SAFETY: the surface is the bridge's own.
        if unsafe { (self.egl.eglSwapBuffers)(self.display, surface) } == 0 {
            return Err(unsafe { (self.egl.eglGetError)() });
        }
        Ok(())
    }

    /// The swap interval (vsync: 1 on, 0 off).
    pub fn swap_interval(&self, interval: EGLint) -> bool {
        // SAFETY: plain value call.
        (unsafe { (self.egl.eglSwapInterval)(self.display, interval) }) != 0
    }

    /// `(width, height)` of `surface` in pixels.
    pub fn surface_size(&self, surface: EGLSurface) -> (EGLint, EGLint) {
        let mut w = 0;
        let mut h = 0;
        // SAFETY: output slots outlive the call.
        unsafe {
            (self.egl.eglQuerySurface)(self.display, surface, EGL_WIDTH, &mut w);
            (self.egl.eglQuerySurface)(self.display, surface, EGL_HEIGHT, &mut h);
        }
        (w, h)
    }

    /// Destroy `surface` (the context stays).
    pub fn destroy_surface(&self, surface: EGLSurface) {
        if surface != EGL_NO_SURFACE {
            // SAFETY: the bridge's own surface.
            unsafe { (self.egl.eglDestroySurface)(self.display, surface) };
        }
    }

    /// Destroy `context`.
    pub fn destroy_context(&self, context: EGLContext) {
        if context != EGL_NO_CONTEXT {
            // SAFETY: the bridge's own context.
            unsafe { (self.egl.eglDestroyContext)(self.display, context) };
        }
    }

    /// The context current on the calling thread.
    pub fn current_context(&self) -> EGLContext {
        // SAFETY: plain query.
        unsafe { (self.egl.eglGetCurrentContext)() }
    }

    /// `eglTerminate` the display.
    pub fn terminate(&self) {
        // SAFETY: plain teardown.
        unsafe { (self.egl.eglTerminate)(self.display) };
    }

    /// The last EGL error, for logs.
    pub fn last_error(&self) -> EGLint {
        // SAFETY: plain query.
        unsafe { (self.egl.eglGetError)() }
    }
}

// ---------------------------------------------------------------------------
// The window state machine
// ---------------------------------------------------------------------------

/// One hosted game window: its EGL context, the surface currently backing
/// it, and the window the surface was made for.
unsafe impl Send for Window {}
pub struct Window {
    pub context: EGLContext,
    surface: EGLSurface,
    window: EGLNativeWindowType,
    /// Set when the window went away and a new one has not arrived yet:
    /// swaps are skipped until [`Window::attach`] rebuilds the surface.
    surface_lost: bool,
    /// The pixel size at the last successful swap.
    size: (EGLint, EGLint),
}

impl Window {
    /// Create the context and the first surface for `window`.
    pub fn new(display: &mut Display, window: EGLNativeWindowType, share: EGLContext) -> Result<Window, EglError> {
        display.choose_config()?;
        let context = display.create_context(share)?;
        let surface = display.create_surface(window)?;
        display.make_current(surface, context)?;
        let size = display.surface_size(surface);
        Ok(Window { context, surface, window, surface_lost: false, size })
    }

    /// The surface handle (EGL_NO_SURFACE while lost).
    pub fn surface(&self) -> EGLSurface {
        if self.surface_lost { EGL_NO_SURFACE } else { self.surface }
    }

    /// The native window the surface is backed by.
    pub fn window(&self) -> EGLNativeWindowType {
        self.window
    }

    /// The last known pixel size.
    pub fn size(&self) -> (EGLint, EGLint) {
        self.size
    }

    /// True when the surface is gone and no new window arrived yet.
    pub fn surface_lost(&self) -> bool {
        self.surface_lost
    }

    /// Swap the window's buffers; rebuilds the surface first when a new
    /// window is pending. A failed swap marks the surface lost.
    pub fn swap(&mut self, display: &Display) -> Result<(), i32> {
        if self.surface_lost {
            return Ok(());
        }
        match display.swap_buffers(self.surface) {
            Ok(()) => {
                self.size = display.surface_size(self.surface);
                Ok(())
            }
            Err(code) => {
                self.surface_lost = true;
                Err(code)
            }
        }
    }

    /// The window went away: forget the surface, keep the context.
    pub fn detach(&mut self, display: &Display) {
        display.destroy_surface(self.surface);
        self.surface = EGL_NO_SURFACE;
        self.surface_lost = true;
        display.release_thread();
    }

    /// A new window arrived (or the first one after a loss): rebuild the
    /// surface on the existing context and make it current again.
    pub fn attach(&mut self, display: &Display, window: EGLNativeWindowType) -> Result<(), EglError> {
        if !self.surface_lost && self.surface != EGL_NO_SURFACE {
            display.destroy_surface(self.surface);
        }
        let surface = display.create_surface(window)?;
        display.make_current(surface, self.context)?;
        self.surface = surface;
        self.window = window;
        self.surface_lost = false;
        self.size = display.surface_size(surface);
        Ok(())
    }

    /// Tear the surface and the context down.
    pub fn destroy(&mut self, display: &Display) {
        display.release_thread();
        if self.surface != EGL_NO_SURFACE {
            display.destroy_surface(self.surface);
        }
        display.destroy_context(self.context);
        self.surface = EGL_NO_SURFACE;
        self.context = EGL_NO_CONTEXT;
        self.surface_lost = true;
    }
}

/// The pending-window slot shared between the UI thread (which hands
/// windows over) and the game thread (which rebuilds the surface).
#[derive(Default)]
pub struct PendingWindow {
    inner: Mutex<Option<EGLNativeWindowType>>,
}

impl PendingWindow {
    pub fn new() -> PendingWindow {
        PendingWindow::default()
    }

    /// Offer `window` (or `None` for "the window is gone"). The game
    /// thread takes it at its next swap.
    pub fn set(&self, window: Option<EGLNativeWindowType>) {
        let mut slot = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        *slot = Some(window.unwrap_or(std::ptr::null_mut()));
    }

    /// Take the pending window, if any: `Some(None)` means a loss.
    pub fn take(&self) -> Option<Option<EGLNativeWindowType>> {
        let mut slot = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        slot.take().map(|w| if w.is_null() { None } else { Some(w) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    // A fake EGL: one config, surfaces are made-up non-null handles, and
    // every call is recorded so the state machine's calls can be asserted.
    thread_local! {
        static CALLS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
        static SURFACE_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn record(name: &'static str) {
        CALLS.with(|c| c.borrow_mut().push(name));
    }

    unsafe extern "C" fn fake_get_display(_d: EGLDisplay) -> EGLDisplay {
        record("get_display");
        1 as EGLDisplay
    }
    unsafe extern "C" fn fake_initialize(_d: EGLDisplay, major: *mut EGLint, minor: *mut EGLint) -> EGLBoolean {
        record("initialize");
        *major = 1;
        *minor = 5;
        1
    }
    unsafe extern "C" fn fake_terminate(_d: EGLDisplay) -> EGLBoolean {
        record("terminate");
        1
    }
    unsafe extern "C" fn fake_get_error() -> EGLint {
        EGL_SUCCESS
    }
    unsafe extern "C" fn fake_bind_api(_api: u32) -> EGLBoolean {
        1
    }
    unsafe extern "C" fn fake_choose_config(
        _d: EGLDisplay,
        attribs: *const EGLint,
        configs: *mut EGLConfig,
        _size: EGLint,
        num: *mut EGLint,
    ) -> EGLBoolean {
        record("choose_config");
        // Accept ES2 requests only, like a GLES2-only device would.
        let mut i = 0;
        let mut renderable = 0;
        while *attribs.add(i) != EGL_NONE {
            if *attribs.add(i) == EGL_RENDERABLE_TYPE {
                renderable = *attribs.add(i + 1);
            }
            i += 2;
        }
        if renderable == EGL_OPENGL_ES3_BIT {
            *num = 0;
            return 0;
        }
        *configs = 7 as EGLConfig;
        *num = 1;
        1
    }
    unsafe extern "C" fn fake_get_config_attrib(
        _d: EGLDisplay,
        _c: EGLConfig,
        attribute: EGLint,
        value: *mut EGLint,
    ) -> EGLBoolean {
        *value = match attribute {
            EGL_NATIVE_VISUAL_ID => 1, // HAL_PIXEL_FORMAT_RGBA_8888
            EGL_DEPTH_SIZE => 24,
            _ => 0,
        };
        1
    }
    unsafe extern "C" fn fake_create_window_surface(
        _d: EGLDisplay,
        _c: EGLConfig,
        _w: EGLNativeWindowType,
        _a: *const EGLint,
    ) -> EGLSurface {
        record("create_window_surface");
        0x100 as EGLSurface
    }
    unsafe extern "C" fn fake_destroy_surface(_d: EGLDisplay, _s: EGLSurface) -> EGLBoolean {
        record("destroy_surface");
        1
    }
    unsafe extern "C" fn fake_create_context(
        _d: EGLDisplay,
        _c: EGLConfig,
        _share: EGLContext,
        _a: *const EGLint,
    ) -> EGLContext {
        record("create_context");
        0x200 as EGLContext
    }
    unsafe extern "C" fn fake_destroy_context(_d: EGLDisplay, _c: EGLContext) -> EGLBoolean {
        record("destroy_context");
        1
    }
    unsafe extern "C" fn fake_make_current(_d: EGLDisplay, draw: EGLSurface, _read: EGLSurface, _ctx: EGLContext) -> EGLBoolean {
        record(if draw == EGL_NO_SURFACE { "make_current_none" } else { "make_current" });
        1
    }
    unsafe extern "C" fn fake_get_current_context() -> EGLContext {
        0x200 as EGLContext
    }
    unsafe extern "C" fn fake_swap_buffers(_d: EGLDisplay, _s: EGLSurface) -> EGLBoolean {
        record("swap_buffers");
        if SURFACE_FAILS.with(|f| f.get()) { 0 } else { 1 }
    }
    unsafe extern "C" fn fake_swap_interval(_d: EGLDisplay, _i: EGLint) -> EGLBoolean {
        1
    }
    unsafe extern "C" fn fake_query_surface(_d: EGLDisplay, _s: EGLSurface, attribute: EGLint, value: *mut EGLint) -> EGLBoolean {
        *value = match attribute {
            EGL_WIDTH => 1920,
            _ => 1080,
        };
        1
    }

    fn fake_egl() -> Egl {
        Egl {
            eglGetDisplay: fake_get_display,
            eglInitialize: fake_initialize,
            eglTerminate: fake_terminate,
            eglGetError: fake_get_error,
            eglBindAPI: fake_bind_api,
            eglChooseConfig: fake_choose_config,
            eglGetConfigAttrib: fake_get_config_attrib,
            eglCreateWindowSurface: fake_create_window_surface,
            eglDestroySurface: fake_destroy_surface,
            eglCreateContext: fake_create_context,
            eglDestroyContext: fake_destroy_context,
            eglMakeCurrent: fake_make_current,
            eglGetCurrentContext: fake_get_current_context,
            eglSwapBuffers: fake_swap_buffers,
            eglSwapInterval: fake_swap_interval,
            eglQuerySurface: fake_query_surface,
        }
    }

    fn calls() -> Vec<&'static str> {
        CALLS.with(|c| c.borrow().clone())
    }

    #[test]
    fn config_attribs_are_terminated_and_request_the_version() {
        let es3 = config_attribs(CONFIG_REQUESTS[0]);
        assert_eq!(es3.last(), Some(&EGL_NONE));
        assert_eq!(es3.len() % 2, 1);
        let i = es3.iter().position(|v| *v == EGL_RENDERABLE_TYPE).unwrap();
        assert_eq!(es3[i + 1], EGL_OPENGL_ES3_BIT);
        let es2 = config_attribs(CONFIG_REQUESTS[1]);
        let i = es2.iter().position(|v| *v == EGL_RENDERABLE_TYPE).unwrap();
        assert_eq!(es2[i + 1], EGL_OPENGL_ES2_BIT);
        assert_eq!(context_attribs(2), vec![EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE]);
    }

    #[test]
    fn falls_back_to_the_es2_config_when_es3_is_refused() {
        CALLS.with(|c| c.borrow_mut().clear());
        let mut display = Display::with_egl(fake_egl()).unwrap();
        let chosen = display.choose_config().unwrap();
        assert_eq!(chosen.request, CONFIG_REQUESTS[1]);
        assert_eq!(chosen.visual_id, 1);
        assert_eq!(chosen.depth_bits, 24);
        assert_eq!(calls().iter().filter(|c| **c == "choose_config").count(), 2);
        // Second call is idempotent: no further choose_config.
        let again = display.choose_config().unwrap();
        assert_eq!(again.request, CONFIG_REQUESTS[1]);
        assert_eq!(calls().iter().filter(|c| **c == "choose_config").count(), 2);
        let _ = display.swap_interval(1);
        assert_eq!(display.current_context() as usize, 0x200);
        display.terminate();
        assert!(calls().contains(&"terminate"));
    }

    #[test]
    fn window_survives_surface_loss_and_rebuild() {
        CALLS.with(|c| c.borrow_mut().clear());
        SURFACE_FAILS.with(|f| f.set(false));
        let mut display = Display::with_egl(fake_egl()).unwrap();
        let mut window = Window::new(&mut display, 0x1000 as EGLNativeWindowType, EGL_NO_CONTEXT).unwrap();
        assert_eq!(window.size(), (1920, 1080));
        assert!(!window.surface_lost());
        window.swap(&display).unwrap();

        // The surface starts failing: the swap reports it and the window
        // marks the surface lost; further swaps are harmless no-ops.
        SURFACE_FAILS.with(|f| f.set(true));
        assert!(window.swap(&display).is_err());
        assert!(window.surface_lost());
        assert_eq!(window.surface(), EGL_NO_SURFACE);
        window.swap(&display).unwrap();

        // The UI thread hands over a new window: the game thread rebuilds.
        window.detach(&display);
        window.attach(&display, 0x2000 as EGLNativeWindowType).unwrap();
        assert!(!window.surface_lost());
        assert_eq!(window.window() as usize, 0x2000);
        assert_eq!(window.surface() as usize, 0x100);
        SURFACE_FAILS.with(|f| f.set(false));
        window.swap(&display).unwrap();

        window.destroy(&display);
        let calls = calls();
        assert!(calls.contains(&"destroy_context"));
        assert!(calls.contains(&"make_current_none"));
    }

    #[test]
    fn pending_window_carries_loss_and_arrival() {
        let pending = PendingWindow::new();
        assert_eq!(pending.take(), None);
        pending.set(Some(0x1 as EGLNativeWindowType));
        assert_eq!(pending.take(), map_arrived(0x1));
        assert_eq!(pending.take(), None);
        pending.set(None);
        assert_eq!(pending.take(), Some(None));
    }

    fn map_arrived(w: usize) -> Option<Option<EGLNativeWindowType>> {
        Some(Some(w as EGLNativeWindowType))
    }

    #[test]
    fn errors_read_as_sentences() {
        assert!(EglError::Initialize(0x3001).to_string().contains("eglInitialize"));
        assert!(EglError::NoWindow.to_string().contains("no window"));
    }
}
