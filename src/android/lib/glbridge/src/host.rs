//! The window host: the C functions the game's LWJGL component calls
//! through the pointers [`crate::jni_bridge`] hands it.
//!
//! There is one hosted window per process. Its handle is the value
//! `CreateContext` returns; the game passes it back to every other
//! function. The EGL side lives in [`crate::egl`], the input queue in
//! [`crate::events`], and the two meet here:
//!
//! - `CreateContext` takes the window the shell parked (waiting briefly
//!   for one when the game boots before the surface exists), opens the
//!   display, creates the context and the first surface;
//! - `SwapBuffers` rebuilds the surface when the shell parked a new
//!   window (a rotation, the activity coming back) and skips drawing
//!   while the surface is gone;
//! - `PumpEvents` drains the queue into the game's callbacks, on the
//!   game thread.
//!
//! The functions have a C ABI and no Rust types in their signatures, so
//! the same code is what runs on the device and what the host tests call.

use std::os::raw::{c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::egl::{Display, EglError, PendingWindow, Window, EGL_BAD_NATIVE_WINDOW, EGL_BAD_SURFACE};
use crate::events::{Callbacks, Event, EventQueue, WindowHandle};
use crate::input::TouchInput;

/// How long `CreateContext` waits for the shell to hand over a window.
pub const SURFACE_WAIT: Duration = Duration::from_secs(20);

static TEST_EGL: Mutex<Option<crate::egl::Egl>> = Mutex::new(None);
static TEST_WAIT: Mutex<Option<Duration>> = Mutex::new(None);

fn surface_wait() -> Duration {
    TEST_WAIT.lock().unwrap_or_else(|p| p.into_inner()).unwrap_or(SURFACE_WAIT)
}

fn open_display() -> Result<Display, EglError> {
    match *TEST_EGL.lock().unwrap_or_else(|p| p.into_inner()) {
        Some(egl) => Display::with_egl(egl),
        None => Display::open(),
    }
}

/// Tests: drive the host through a fake EGL table and shorten the
/// surface wait.
pub fn install_for_tests(egl: Option<crate::egl::Egl>, wait: Option<Duration>) {
    *TEST_EGL.lock().unwrap_or_else(|p| p.into_inner()) = egl;
    *TEST_WAIT.lock().unwrap_or_else(|p| p.into_inner()) = wait;
}

/// The one hosted window's state, behind a lock the game thread and the
/// shell thread share.
pub struct Host {
    display: Option<Display>,
    window: Option<Window>,
    /// The handle the game knows the window by (0 = no window).
    pub handle: WindowHandle,
    pending: PendingWindow,
    pub(crate) touch: TouchInput,
    visible: bool,
    hints: Vec<(c_int, c_int)>,
    /// The game said it is ready to take input (`nativeSetInputReady`).
    pub input_ready: bool,
    /// Diagnostics of the last EGL failure, for the console.
    pub last_error: String,
}

// The host's handles are used under its lock.
unsafe impl Send for Host {}

/// Everything the JNI natives and the shell share: the host, the queue,
/// the callbacks and the grab flag the shell reads to show state.
pub struct Bridge {
    pub host: Mutex<Host>,
    pub callbacks: Callbacks,
    pub queue: EventQueue,
    pub grabbed: AtomicBool,
    pub cursor_shape: Mutex<c_int>,
    /// The in-process clipboard the game copies to and pastes from.
    pub clipboard: Mutex<Vec<u8>>,
}

static BRIDGE: OnceLock<Bridge> = OnceLock::new();

impl Bridge {
    /// The process-wide bridge.
    pub fn global() -> &'static Bridge {
        BRIDGE.get_or_init(|| Bridge {
            host: Mutex::new(Host::new()),
            callbacks: Callbacks::default(),
            queue: EventQueue::new(),
            grabbed: AtomicBool::new(false),
            cursor_shape: Mutex::new(0),
            clipboard: Mutex::new(Vec::new()),
        })
    }

    fn note(&self, line: &str) {
        if let Some(log) = SINK.read().unwrap_or_else(|p| p.into_inner()).as_ref() {
            log(line);
        } else {
            eprintln!("{line}");
        }
    }

    fn queue(&self, events: Vec<Event>) {
        for event in events {
            self.queue.push(event);
        }
    }
}

impl Host {
    /// An empty host: no display, no window.
    pub fn new() -> Host {
        Host {
            display: None,
            window: None,
            handle: 0,
            pending: PendingWindow::new(),
            touch: TouchInput::new(1.0, 1.0),
            visible: false,
            hints: Vec::new(),
            input_ready: false,
            last_error: String::new(),
        }
    }

    /// Park `window` (or `None` when the surface is destroyed) for the
    /// game thread; wakes a `CreateContext` that is still waiting.
    pub fn set_window(&self, window: Option<*mut c_void>) {
        self.pending.set(window);
    }
}

impl Default for Host {
    fn default() -> Self {
        Host::new()
    }
}

// ---------------------------------------------------------------------------
// Window creation
// ---------------------------------------------------------------------------

/// Take the parked window, waiting up to [`SURFACE_WAIT`] for one when
/// the game booted before the shell had a surface.
fn wait_for_window(pending: &PendingWindow) -> Option<*mut c_void> {
    let deadline = Instant::now() + surface_wait();
    loop {
        match pending.take() {
            // A loss parked before the window existed is not a window.
            Some(None) => {}
            Some(Some(window)) => return Some(window),
            None => {}
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn egl_message(error: EglError) -> String {
    error.to_string()
}

// ---------------------------------------------------------------------------
// The host functions (C ABI)
// ---------------------------------------------------------------------------

/// `Init`: the component's `glfwInit`. Nothing to do until a window is
/// created; answers `GLFW_TRUE`.
pub extern "C" fn host_init() -> c_int {
    1
}

/// `CreateContext(share)`: create the window and its GLES context on the
/// calling (game) thread. Returns the window handle, or 0 when no window
/// arrived or EGL refused.
pub extern "C" fn host_create_context(_share: i64) -> WindowHandle {
    let bridge = Bridge::global();
    let mut host = bridge.host.lock().unwrap_or_else(|p| p.into_inner());
    if host.window.is_some() {
        return host.handle;
    }
    let Some(window) = wait_for_window(&host.pending) else {
        host.last_error = EglError::NoWindow.to_string();
        drop(host);
        bridge.note(&format!("[glbridge] {}", EglError::NoWindow));
        return 0;
    };
    let mut display = match open_display() {
        Ok(display) => display,
        Err(error) => {
            host.last_error = egl_message(error.clone());
            let message = egl_message(error);
            drop(host);
            bridge.note(&format!("[glbridge] {message}"));
            return 0;
        }
    };
    match Window::new(&mut display, window, std::ptr::null_mut()) {
        Ok(window_state) => {
            let (width, height) = window_state.size();
            host.touch.resize(width as f32, height as f32);
            host.handle = 1;
            host.visible = true;
            host.window = Some(window_state);
            host.display = Some(display);
            let size_event = Event::WindowSize { width, height };
            drop(host);
            bridge.queue.push(size_event);
            1
        }
        Err(error) => {
            let message = egl_message(error);
            host.last_error = message.clone();
            display.terminate();
            drop(host);
            bridge.note(&format!("[glbridge] {message}"));
            0
        }
    }
}

/// `GetCurrentContext`: the hosted window's handle.
pub extern "C" fn host_get_current_context() -> WindowHandle {
    let bridge = Bridge::global();
    let host = bridge.host.lock().unwrap_or_else(|p| p.into_inner());
    match (&host.window, &host.display) {
        (Some(_), Some(display)) if display.current_context() != std::ptr::null_mut() => host.handle,
        _ => 0,
    }
}

/// `MakeCurrent(window)`: bind (or with 0, unbind) the context on the
/// calling thread.
pub extern "C" fn host_make_current(window: WindowHandle) {
    let bridge = Bridge::global();
    let mut host = bridge.host.lock().unwrap_or_else(|p| p.into_inner());
    if window == 0 || host.window.is_none() {
        if let Some(display) = &host.display {
            display.release_thread();
        }
        return;
    }
    if let (Some(state), Some(display)) = (host.window.as_ref(), host.display.as_ref()) {
        if state.surface_lost() {
            // Nothing to draw on until a new window arrives; leave the
            // thread unbound so the game's GL calls fail softly.
            display.release_thread();
            return;
        }
        if let Err(error) = display.make_current(state.surface(), state.context) {
            host.last_error = error.to_string();
            drop(host);
            bridge.note(&format!("[glbridge] {error}"));
        }
    }
}

/// `Terminate`: tear the window and the display down.
pub extern "C" fn host_terminate() {
    let bridge = Bridge::global();
    let mut host = bridge.host.lock().unwrap_or_else(|p| p.into_inner());
    let Host { window: window_slot, display: display_slot, .. } = &mut *host;
    if let (Some(state), Some(display)) = (window_slot.as_mut(), display_slot.as_ref()) {
        state.destroy(display);
    }
    if let Some(display) = display_slot.as_ref() {
        display.terminate();
    }
    host.window = None;
    host.display = None;
    host.handle = 0;
    host.visible = false;
    drop(host);
    bridge.queue.stop_waiting();
}

/// `SetWindowHint(hint, value)`: recorded; the host has one window shape.
pub extern "C" fn host_set_window_hint(hint: c_int, value: c_int) {
    let bridge = Bridge::global();
    let mut host = bridge.host.lock().unwrap_or_else(|p| p.into_inner());
    host.hints.push((hint, value));
}

/// `SwapBuffers(window)`: present the frame. Rebuilds the surface first
/// when the shell parked a new window, and does nothing while the
/// surface is gone.
pub extern "C" fn host_swap_buffers(window: WindowHandle) {
    let bridge = Bridge::global();
    let mut host = bridge.host.lock().unwrap_or_else(|p| p.into_inner());
    if window == 0 || host.window.is_none() || host.display.is_none() {
        return;
    }
    let Host { window: window_slot, display: display_slot, touch, pending, last_error, .. } = &mut *host;
    let display = display_slot.as_ref().expect("checked above");
    let state = window_slot.as_mut().expect("checked above");
    // Window changes parked by the shell since the last swap.
    loop {
        match pending.take() {
            Some(None) => {
                state.detach(display);
                bridge.queue.push(Event::CursorEnter { entered: false });
            }
            Some(Some(new_window)) => match state.attach(display, new_window) {
                Ok(()) => {
                    let (width, height) = state.size();
                    touch.resize(width as f32, height as f32);
                    bridge.queue.push(Event::WindowSize { width, height });
                    bridge.queue.push(Event::CursorEnter { entered: true });
                }
                Err(error) => {
                    *last_error = error.to_string();
                    drop(host);
                    bridge.note(&format!("[glbridge] {error}"));
                    return;
                }
            },
            None => break,
        }
    }
    if let Err(code) = state.swap(display) {
        // The window went away under us (or the context was lost):
        // unbind until a new window arrives. The two "window" errors are
        // the normal case; anything else is worth a line on the console.
        if code != EGL_BAD_SURFACE && code != EGL_BAD_NATIVE_WINDOW {
            *last_error = format!("eglSwapBuffers failed (EGL error 0x{code:04x})");
            bridge.note(&format!("[glbridge] eglSwapBuffers failed (EGL error 0x{code:04x})"));
        }
        state.detach(display);
        bridge.queue.push(Event::CursorEnter { entered: false });
    }
}

/// `SwapInterval(interval)`: vsync on (1) or off (0).
pub extern "C" fn host_swap_interval(interval: c_int) {
    let bridge = Bridge::global();
    let host = bridge.host.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(display) = host.display.as_ref() {
        display.swap_interval(interval);
    }
}

/// `StartPumping`: the game is about to poll events.
pub extern "C" fn host_start_pumping() {}

/// `StopPumping`: the game is done polling.
pub extern "C" fn host_stop_pumping() {}

/// `PumpEvents(window)`: deliver the queued input to the game's
/// callbacks on this thread.
///
/// # Safety
/// Must run on the game's thread (the callbacks re-enter the game's VM).
pub unsafe extern "C" fn host_pump_events(window: WindowHandle) {
    let bridge = Bridge::global();
    let events = bridge.queue.drain();
    if events.is_empty() {
        return;
    }
    let handle = if window == 0 {
        bridge.host.lock().unwrap_or_else(|p| p.into_inner()).handle
    } else {
        window
    };
    // SAFETY: the contract above — the game thread, inside a pump.
    unsafe { bridge.callbacks.dispatch(handle, &events) };
}

// ---------------------------------------------------------------------------
// Shell entry points (called from the launcher's own JNI)
// ---------------------------------------------------------------------------

/// The shell hands over a window (`None` = the surface is gone).
pub fn shell_set_window(window: Option<*mut c_void>) {
    Bridge::global().host.lock().unwrap_or_else(|p| p.into_inner()).set_window(window);
}

/// The shell forwards a touch pointer event (pixels, relative to the
/// surface); returns the number of game events queued.
pub fn shell_motion(motion: crate::input::Motion, pointer: u32, x: f32, y: f32, now_ms: u64) -> usize {
    let bridge = Bridge::global();
    let events = {
        let mut host = bridge.host.lock().unwrap_or_else(|p| p.into_inner());
        host.touch.motion(motion, pointer, x, y, now_ms)
    };
    let count = events.len();
    bridge.queue(events);
    count
}

/// The shell forwards a key press; returns whether the game was told.
pub fn shell_key(keycode: i32, scancode: i32, action: i32, meta_state: i32) -> bool {
    let bridge = Bridge::global();
    match crate::input::key_event(keycode, scancode, action, meta_state) {
        Some(event) => {
            bridge.queue.push(event);
            true
        }
        None => false,
    }
}

/// The shell forwards a typed character (an IME commit).
pub fn shell_char(codepoint: u32) {
    Bridge::global().queue.push(Event::Char { codepoint });
}

/// The shell forwards a mouse hover (pixels, relative to the surface).
pub fn shell_hover(x: f32, y: f32) {
    let bridge = Bridge::global();
    let events = bridge.host.lock().unwrap_or_else(|p| p.into_inner()).touch.hover(x, y);
    bridge.queue(events);
}

/// The shell forwards a mouse wheel (units).
pub fn shell_wheel(dx: f32, dy: f32) {
    let bridge = Bridge::global();
    let events = bridge.host.lock().unwrap_or_else(|p| p.into_inner()).touch.wheel(dx, dy);
    bridge.queue(events);
}

/// The shell forwards a real mouse button (GLFW button and action).
pub fn shell_mouse_button(button: i32, action: i32) {
    let bridge = Bridge::global();
    let events = bridge.host.lock().unwrap_or_else(|p| p.into_inner()).touch.mouse_button(button, action, 0);
    bridge.queue(events);
}

/// The shell resizes the input surface (the window's pixel size).
pub fn shell_resize(width: i32, height: i32) {
    let bridge = Bridge::global();
    let mut host = bridge.host.lock().unwrap_or_else(|p| p.into_inner());
    host.touch.resize(width.max(1) as f32, height.max(1) as f32);
    drop(host);
    bridge.queue.push(Event::WindowSize { width, height });
}

/// True while the game holds the mouse (the shell shows a "grabbed" state).
pub fn shell_grabbed() -> bool {
    Bridge::global().grabbed.load(Ordering::Acquire)
}

/// The window's pixel size as the host last saw it.
pub fn shell_window_size() -> (i32, i32) {
    let host = Bridge::global().host.lock().unwrap_or_else(|p| p.into_inner());
    match host.window.as_ref() {
        Some(state) => state.size(),
        None => (0, 0),
    }
}

/// The host's last EGL diagnostic ("" when none).
pub fn shell_last_error() -> String {
    Bridge::global().host.lock().unwrap_or_else(|p| p.into_inner()).last_error.clone()
}

static SINK: std::sync::RwLock<Option<Box<dyn Fn(&str) + Send + Sync>>> = std::sync::RwLock::new(None);

/// Install a diagnostic sink (the engine log); `None` reverts to stderr.
pub fn shell_set_log_sink(sink: Option<Box<dyn Fn(&str) + Send + Sync>>) {
    *SINK.write().unwrap_or_else(|p| p.into_inner()) = sink;
}

/// Whether a window exists (the shell shows the surface as live).
pub fn shell_has_window() -> bool {
    Bridge::global().host.lock().unwrap_or_else(|p| p.into_inner()).window.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::egl::native_window::NativeWindowTable;
    use crate::egl::{Egl, EGL_NATIVE_VISUAL_ID, EGL_SUCCESS, EGL_WIDTH};
    use std::sync::atomic::AtomicUsize;

    // A fake EGL: one config, surfaces are non-null handles, swaps
    // succeed unless a test flips SWAP_FAILS.
    unsafe extern "C" fn t_get_display(_d: crate::egl::EGLDisplay) -> crate::egl::EGLDisplay {
        1 as _
    }
    unsafe extern "C" fn t_initialize(_d: crate::egl::EGLDisplay, major: *mut i32, minor: *mut i32) -> u32 {
        *major = 1;
        *minor = 5;
        1
    }
    unsafe extern "C" fn t_terminate(_d: crate::egl::EGLDisplay) -> u32 {
        1
    }
    unsafe extern "C" fn t_get_error() -> i32 {
        if SWAP_FAILS.load(Ordering::SeqCst) {
            crate::egl::EGL_BAD_SURFACE
        } else {
            EGL_SUCCESS
        }
    }
    unsafe extern "C" fn t_bind_api(_a: u32) -> u32 {
        1
    }
    unsafe extern "C" fn t_choose_config(
        _d: crate::egl::EGLDisplay,
        _a: *const i32,
        configs: *mut crate::egl::EGLConfig,
        _s: i32,
        num: *mut i32,
    ) -> u32 {
        *configs = 7 as _;
        *num = 1;
        1
    }
    unsafe extern "C" fn t_get_config_attrib(
        _d: crate::egl::EGLDisplay,
        _c: crate::egl::EGLConfig,
        attribute: i32,
        value: *mut i32,
    ) -> u32 {
        *value = match attribute {
            EGL_NATIVE_VISUAL_ID => 1,
            crate::egl::EGL_DEPTH_SIZE => 24,
            _ => 0,
        };
        1
    }
    unsafe extern "C" fn t_create_window_surface(
        _d: crate::egl::EGLDisplay,
        _c: crate::egl::EGLConfig,
        _w: *mut c_void,
        _a: *const i32,
    ) -> crate::egl::EGLSurface {
        0x100 as _
    }
    unsafe extern "C" fn t_destroy_surface(_d: crate::egl::EGLDisplay, _s: crate::egl::EGLSurface) -> u32 {
        1
    }
    unsafe extern "C" fn t_create_context(
        _d: crate::egl::EGLDisplay,
        _c: crate::egl::EGLConfig,
        _share: crate::egl::EGLContext,
        _a: *const i32,
    ) -> crate::egl::EGLContext {
        0x200 as _
    }
    unsafe extern "C" fn t_destroy_context(_d: crate::egl::EGLDisplay, _c: crate::egl::EGLContext) -> u32 {
        1
    }
    unsafe extern "C" fn t_make_current(
        _d: crate::egl::EGLDisplay,
        _draw: crate::egl::EGLSurface,
        _read: crate::egl::EGLSurface,
        _ctx: crate::egl::EGLContext,
    ) -> u32 {
        1
    }
    unsafe extern "C" fn t_get_current_context() -> crate::egl::EGLContext {
        0x200 as _
    }
    static SWAP_FAILS: AtomicBool = AtomicBool::new(false);
    static SWAPS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn t_swap_buffers(_d: crate::egl::EGLDisplay, _s: crate::egl::EGLSurface) -> u32 {
        SWAPS.fetch_add(1, Ordering::SeqCst);
        if SWAP_FAILS.load(Ordering::SeqCst) {
            return 0;
        }
        1
    }
    unsafe extern "C" fn t_swap_interval(_d: crate::egl::EGLDisplay, _i: i32) -> u32 {
        1
    }
    unsafe extern "C" fn t_query_surface(
        _d: crate::egl::EGLDisplay,
        _s: crate::egl::EGLSurface,
        attribute: i32,
        value: *mut i32,
    ) -> u32 {
        *value = if attribute == EGL_WIDTH { 800 } else { 480 };
        1
    }

    fn fake_egl() -> Egl {
        Egl {
            eglGetDisplay: t_get_display,
            eglInitialize: t_initialize,
            eglTerminate: t_terminate,
            eglGetError: t_get_error,
            eglBindAPI: t_bind_api,
            eglChooseConfig: t_choose_config,
            eglGetConfigAttrib: t_get_config_attrib,
            eglCreateWindowSurface: t_create_window_surface,
            eglDestroySurface: t_destroy_surface,
            eglCreateContext: t_create_context,
            eglDestroyContext: t_destroy_context,
            eglMakeCurrent: t_make_current,
            eglGetCurrentContext: t_get_current_context,
            eglSwapBuffers: t_swap_buffers,
            eglSwapInterval: t_swap_interval,
            eglQuerySurface: t_query_surface,
        }
    }

    unsafe extern "C" fn nw_acquire(_w: *mut c_void) {}
    unsafe extern "C" fn nw_release(_w: *mut c_void) {}
    unsafe extern "C" fn nw_geometry(_w: *mut c_void, _width: c_int, _height: c_int, _format: c_int) -> c_int {
        0
    }
    unsafe extern "C" fn nw_width(_w: *mut c_void) -> c_int {
        800
    }
    unsafe extern "C" fn nw_height(_w: *mut c_void) -> c_int {
        480
    }

    /// The host test: install the fakes, keep it to one test so the
    /// process-wide bridge is driven in a known order.
    #[test]
    fn the_host_functions_drive_one_window_end_to_end() {
        crate::egl::native_window::NativeWindowTable::install_for_tests(NativeWindowTable {
            acquire: nw_acquire,
            release: nw_release,
            set_buffers_geometry: nw_geometry,
            get_width: nw_width,
            get_height: nw_height,
        });
        install_for_tests(Some(fake_egl()), Some(Duration::from_millis(120)));
        let bridge = Bridge::global();
        let logged = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink_log = logged.clone();
        shell_set_log_sink(Some(Box::new(move |line: &str| sink_log.lock().unwrap().push(line.to_string()))));

        // Init and hints are bookkeeping.
        assert_eq!(host_init(), 1);
        host_set_window_hint(0x0002_0001, 0);
        host_set_window_hint(0x0002_0002, 3);
        assert_eq!(bridge.host.lock().unwrap().hints.len(), 2);

        // No window parked: CreateContext waits its (shortened) wait and
        // refuses with a diagnostic, and the error says why.
        assert_eq!(host_create_context(0), 0);
        assert_eq!(shell_last_error(), EglError::NoWindow.to_string());
        assert_eq!(logged.lock().unwrap().last().map(String::as_str), Some("[glbridge] no window has been handed to the host"));
        assert!(!shell_has_window());
        assert_eq!(host_get_current_context(), 0);
        host_swap_buffers(1);
        host_terminate();

        // The shell parks a window: the context comes up, the size is
        // announced to the game and the touch surface is sized.
        shell_set_window(Some(0x1000 as *mut c_void));
        assert_eq!(host_create_context(0), 1);
        assert!(shell_has_window());
        assert_eq!(shell_window_size(), (800, 480));
        assert_eq!(bridge.queue.drain(), vec![Event::WindowSize { width: 800, height: 480 }]);
        // A second CreateContext returns the same window.
        assert_eq!(host_create_context(0), 1);
        host_make_current(1);
        assert_eq!(host_get_current_context(), 1);
        host_swap_interval(1);
        let before = SWAPS.load(Ordering::SeqCst);
        host_swap_buffers(1);
        assert_eq!(SWAPS.load(Ordering::SeqCst), before + 1);

        // Input flows: a tap queues a click, a key queues a key event,
        // and PumpEvents hands them to the registered callbacks.
        shell_set_log_sink(None);
        // The callbacks record into a thread-local the test reads.
        thread_local! {
            static OUT: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
        }
        unsafe extern "C" fn on_button(_w: WindowHandle, button: i32, action: i32, _m: i32) {
            OUT.with(|o| o.borrow_mut().push(format!("button {button} {action}")));
        }
        unsafe extern "C" fn on_key(_w: WindowHandle, key: i32, _s: i32, action: i32, _m: i32) {
            OUT.with(|o| o.borrow_mut().push(format!("key {key} {action}")));
        }
        unsafe extern "C" fn on_pos(_w: WindowHandle, x: f64, y: f64) {
            OUT.with(|o| o.borrow_mut().push(format!("pos {x} {y}")));
        }
        bridge.callbacks.set_mouse_button(on_button as crate::events::MouseButtonCallback as usize);
        bridge.callbacks.set_key(on_key as crate::events::KeyCallback as usize);
        bridge.callbacks.set_cursor_pos(on_pos as crate::events::CursorPosCallback as usize);
        assert_eq!(shell_motion(crate::input::Motion::Down, 0, 100.0, 100.0, 0), 1);
        assert_eq!(shell_motion(crate::input::Motion::Up, 0, 100.0, 100.0, 50), 2);
        assert!(shell_key(29, 30, 0, 0));
        assert!(!shell_key(24, 0, 0, 0));
        host_start_pumping();
        // SAFETY: this is the "game thread" of the test.
        unsafe { host_pump_events(1) };
        host_stop_pumping();
        OUT.with(|o| {
            assert_eq!(
                o.borrow().iter().map(String::as_str).collect::<Vec<_>>(),
                vec!["pos 100 100", "button 0 1", "button 0 0", "key 65 1"]
            );
        });

        // The surface dies under the game: the swap reports it, the host
        // unbinds and later swaps are no-ops until a new window is parked.
        SWAP_FAILS.store(true, Ordering::SeqCst);
        host_swap_buffers(1);
        assert_eq!(bridge.queue.drain(), vec![Event::CursorEnter { entered: false }]);
        let dead = SWAPS.load(Ordering::SeqCst);
        host_swap_buffers(1);
        assert_eq!(SWAPS.load(Ordering::SeqCst), dead);
        host_make_current(1);

        // A new window arrives: the next swap rebuilds the surface and
        // presents on it.
        SWAP_FAILS.store(false, Ordering::SeqCst);
        shell_set_window(Some(0x2000 as *mut c_void));
        host_swap_buffers(1);
        assert_eq!(bridge.queue.drain(), vec![Event::WindowSize { width: 800, height: 480 }, Event::CursorEnter { entered: true }]);
        assert_eq!(SWAPS.load(Ordering::SeqCst), dead + 1);

        // Terminate tears everything down and stops the event waits.
        host_terminate();
        assert!(!shell_has_window());
        assert!(!bridge.queue.wait(Some(Duration::from_millis(10))));
        bridge.queue.reset_waiting();
    }
}
