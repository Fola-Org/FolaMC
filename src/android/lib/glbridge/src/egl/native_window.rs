//! The native window side: `dlopen`/`dlsym` and the handful of
//! `libandroid.so` calls the bridge needs for an `ANativeWindow*`.
//!
//! Nothing here links at build time. `libEGL.so` and `libandroid.so` are
//! resolved when the bridge first needs them, and tests can install a
//! fake table so the window state machine runs on a desktop host.

#![allow(non_camel_case_types)]

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock};

// ---------------------------------------------------------------------------
// libc loader
// ---------------------------------------------------------------------------

const RTLD_NOW: c_int = 0x2;
const RTLD_LOCAL: c_int = 0;

extern "C" {
    #[link_name = "dlopen"]
    fn dlopen_raw(filename: *const c_char, flag: c_int) -> *mut c_void;
    #[link_name = "dlsym"]
    fn dlsym_raw(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    #[link_name = "dlerror"]
    fn dlerror_raw() -> *const c_char;
}

/// `dlopen(path, RTLD_NOW)`, with the loader's own error text on failure.
///
/// # Safety
/// `path` must name a library the current process may load.
pub unsafe fn dlopen_now(path: &CStr) -> Result<*mut c_void, String> {
    let handle = dlopen_raw(path.as_ptr(), RTLD_NOW | RTLD_LOCAL);
    if handle.is_null() {
        let err = dlerror_raw();
        let text = if err.is_null() {
            "unknown loader error".to_string()
        } else {
            CStr::from_ptr(err).to_string_lossy().into_owned()
        };
        return Err(text);
    }
    Ok(handle)
}

/// `dlsym(handle, symbol)`.
///
/// # Safety
/// `handle` must be a live `dlopen` handle.
pub unsafe fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void {
    dlsym_raw(handle, symbol)
}

/// Open the system EGL library.
pub fn dlopen_egl() -> Result<*mut c_void, String> {
    let name = CString::new("libEGL.so").expect("static name");
    // SAFETY: the system EGL library.
    unsafe { dlopen_now(&name) }
}

// ---------------------------------------------------------------------------
// ANativeWindow
// ---------------------------------------------------------------------------

/// Android `WINDOW_FORMAT_*` pixel formats.
pub const WINDOW_FORMAT_RGBA_8888: c_int = 1;
pub const WINDOW_FORMAT_RGBX_8888: c_int = 2;
pub const WINDOW_FORMAT_RGB_565: c_int = 4;

/// The `libandroid.so` entry points the bridge uses.
#[derive(Clone, Copy)]
pub struct NativeWindowTable {
    pub acquire: unsafe extern "C" fn(*mut c_void),
    pub release: unsafe extern "C" fn(*mut c_void),
    pub set_buffers_geometry: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int) -> c_int,
    pub get_width: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub get_height: unsafe extern "C" fn(*mut c_void) -> c_int,
}

static TABLE: OnceLock<NativeWindowTable> = OnceLock::new();
static TEST_TABLE: Mutex<Option<NativeWindowTable>> = Mutex::new(None);

impl NativeWindowTable {
    /// Resolve the table from `libandroid.so`.
    pub unsafe fn load(handle: *mut c_void) -> Result<NativeWindowTable, String> {
        macro_rules! sym {
            ($name:literal) => {{
                let c = CString::new($name).expect("static name");
                let ptr = dlsym(handle, c.as_ptr());
                if ptr.is_null() {
                    return Err(format!("libandroid is missing {}", $name));
                }
                std::mem::transmute::<*mut c_void, _>(ptr)
            }};
        }
        Ok(NativeWindowTable {
            acquire: sym!("ANativeWindow_acquire"),
            release: sym!("ANativeWindow_release"),
            set_buffers_geometry: sym!("ANativeWindow_setBuffersGeometry"),
            get_width: sym!("ANativeWindow_getWidth"),
            get_height: sym!("ANativeWindow_getHeight"),
        })
    }

    /// The table in use: the test table when one is installed, else the
    /// real one loaded from `libandroid.so`.
    pub fn get() -> Result<NativeWindowTable, String> {
        if let Some(t) = *TEST_TABLE.lock().unwrap_or_else(|p| p.into_inner()) {
            return Ok(t);
        }
        if let Some(t) = TABLE.get() {
            return Ok(*t);
        }
        let name = CString::new("libandroid.so").expect("static name");
        let handle = unsafe { dlopen_now(&name)? };
        let table = unsafe { NativeWindowTable::load(handle)? };
        let _ = TABLE.set(table);
        Ok(table)
    }

    /// Install a table for the current test run.
    pub fn install_for_tests(table: NativeWindowTable) {
        *TEST_TABLE.lock().unwrap_or_else(|p| p.into_inner()) = Some(table);
    }
}

/// Ask the window to use `format` for its buffers (`0` keeps the current
/// size). Fails when `libandroid.so` is unavailable (a desktop host).
pub fn set_buffers_geometry(window: *mut c_void, width: c_int, height: c_int, format: c_int) -> Result<(), String> {
    let table = NativeWindowTable::get()?;
    // SAFETY: the caller owns a live ANativeWindow.
    if unsafe { (table.set_buffers_geometry)(window, width, height, format) } != 0 {
        return Err("ANativeWindow_setBuffersGeometry failed".to_string());
    }
    Ok(())
}

/// `(width, height)` of `window` in pixels, or `None` off Android.
pub fn window_size(window: *mut c_void) -> Option<(c_int, c_int)> {
    let table = NativeWindowTable::get().ok()?;
    // SAFETY: the caller owns a live ANativeWindow.
    Some(unsafe { ((table.get_width)(window), (table.get_height)(window)) })
}

/// Add a reference to `window` (the bridge keeps it while it draws).
pub fn acquire(window: *mut c_void) -> Result<(), String> {
    let table = NativeWindowTable::get()?;
    // SAFETY: the caller owns a live ANativeWindow.
    unsafe { (table.acquire)(window) };
    Ok(())
}

/// Drop a reference taken by [`acquire`].
pub fn release(window: *mut c_void) -> Result<(), String> {
    let table = NativeWindowTable::get()?;
    // SAFETY: a reference the bridge took.
    unsafe { (table.release)(window) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static GEOMETRY: Cell<(c_int, c_int, c_int)> = const { Cell::new((0, 0, 0)) };
    }

    unsafe extern "C" fn fake_acquire(_w: *mut c_void) {}
    unsafe extern "C" fn fake_release(_w: *mut c_void) {}
    unsafe extern "C" fn fake_set_geometry(_w: *mut c_void, w: c_int, h: c_int, f: c_int) -> c_int {
        GEOMETRY.with(|g| g.set((w, h, f)));
        0
    }
    unsafe extern "C" fn fake_width(_w: *mut c_void) -> c_int {
        1280
    }
    unsafe extern "C" fn fake_height(_w: *mut c_void) -> c_int {
        720
    }

    #[test]
    fn geometry_and_size_go_through_the_table() {
        NativeWindowTable::install_for_tests(NativeWindowTable {
            acquire: fake_acquire,
            release: fake_release,
            set_buffers_geometry: fake_set_geometry,
            get_width: fake_width,
            get_height: fake_height,
        });
        let w = 0x10 as *mut c_void;
        set_buffers_geometry(w, 0, 0, WINDOW_FORMAT_RGBA_8888).unwrap();
        assert_eq!(GEOMETRY.with(|g| g.get()), (0, 0, WINDOW_FORMAT_RGBA_8888));
        assert_eq!(window_size(w), Some((1280, 720)));
        acquire(w).unwrap();
        release(w).unwrap();
        assert!(GEOMETRY.with(|g| g.get()).0 == 0);
    }
}
