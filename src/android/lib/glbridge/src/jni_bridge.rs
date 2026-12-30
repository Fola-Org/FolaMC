//! The JNI surface: the natives the game's LWJGL component declares and
//! the function pointers it asks the host for.
//!
//! The component (downloaded at run time, never bundled) declares a
//! fixed set of `native` methods on `org.lwjgl.glfw.GLFW`,
//! `org.lwjgl.glfw.CallbackBridge` and `org.lwjgl.opengl.PojavRendererInit`.
//! Their names and signatures are the contract; this module implements
//! every one of them and exports them under the JNI symbol names so the
//! VM can bind them either way:
//!
//! - by symbol lookup, once the engine library is in the class loader's
//!   native library list ([`register_natives`] makes this moot), or
//! - by [`register_natives`], which binds them explicitly right after the
//!   VM is created — the engine calls it, so binding never depends on
//!   where the library was loaded from.
//!
//! `nativeInitializeGLFWNativeBridge` writes the addresses of the
//! host's window functions into the component's `GLFW$Functions`
//! fields; the component then calls them through `JNI.invoke*`.
//!
//! Everything here is plain `extern "C"` with raw pointers: the module
//! compiles on a desktop (where nothing calls it) and links unchanged
//! into the Android engine library.

#![allow(non_snake_case)]

use std::os::raw::{c_char, c_int, c_void};

use crate::events::WindowHandle;
use crate::host;

// ---------------------------------------------------------------------------
// JNI types and table slots
// ---------------------------------------------------------------------------

type JNIEnv = *mut c_void;
type JClass = *mut c_void;
type JObject = *mut c_void;
type JString = *mut c_void;
type JArray = *mut c_void;
type JBoolean = u8;
type JByte = i8;

const JNI_TRUE: JBoolean = 1;

/// `JNINativeInterface` slots of the calls made here.
const FIND_CLASS: usize = 6;
const EXCEPTION_CLEAR: usize = 17;
const GET_OBJECT_CLASS: usize = 31;
const GET_STATIC_FIELD_ID: usize = 144;
const SET_STATIC_LONG_FIELD: usize = 160;
const NEW_STRING_UTF: usize = 167;
const GET_STRING_UTF_CHARS: usize = 169;
const RELEASE_STRING_UTF_CHARS: usize = 170;
const GET_ARRAY_LENGTH: usize = 171;
const GET_BYTE_ARRAY_ELEMENTS: usize = 184;
const RELEASE_BYTE_ARRAY_ELEMENTS: usize = 192;
const SET_DOUBLE_ARRAY_REGION: usize = 214;
const REGISTER_NATIVES: usize = 215;
const EXCEPTION_CHECK: usize = 228;
const GET_DIRECT_BUFFER_ADDRESS: usize = 230;

/// One function off the JNI table.
///
/// # Safety
/// `slot` must name a function whose ABI matches `F`.
unsafe fn jni_fn<F: Copy>(env: JNIEnv, slot: usize) -> Option<F> {
    let table = *(env as *mut *const c_void);
    let pointer = *(table as *const *const c_void).add(slot);
    if pointer.is_null() {
        return None;
    }
    Some(std::mem::transmute_copy::<*const c_void, F>(&pointer))
}

fn exception_pending(env: JNIEnv) -> bool {
    type Check = unsafe extern "C" fn(JNIEnv) -> JBoolean;
    let check = unsafe { jni_fn::<Check>(env, EXCEPTION_CHECK) };
    let Some(check) = check else {
        return false;
    };
    (unsafe { check(env) }) != 0
}

fn clear_exception(env: JNIEnv) {
    type Clear = unsafe extern "C" fn(JNIEnv);
    if let Some(clear) = unsafe { jni_fn::<Clear>(env, EXCEPTION_CLEAR) } {
        unsafe { clear(env) };
    }
}

// ---------------------------------------------------------------------------
// The GLFW$Functions registration
// ---------------------------------------------------------------------------

/// The address of a function, cast through its exact signature so a
/// mismatch is a compile error rather than a silent wrong call.
macro_rules! address {
    ($f:path, $ty:ty) => {
        $f as $ty as usize
    };
}

/// The eleven window functions the component calls through pointers, as
/// `(field name, address)` in the component's own order. Addresses, not
/// typed pointers: the functions have different signatures. Built at
/// run time because addresses are not const values.
pub fn glfw_functions() -> [(&'static str, usize); 11] {
    [
        ("Init", address!(host::host_init, unsafe extern "C" fn() -> c_int)),
        ("CreateContext", address!(host::host_create_context, unsafe extern "C" fn(i64) -> WindowHandle)),
        ("GetCurrentContext", address!(host::host_get_current_context, unsafe extern "C" fn() -> WindowHandle)),
        ("MakeContextCurrent", address!(host::host_make_current, unsafe extern "C" fn(WindowHandle))),
        ("Terminate", address!(host::host_terminate, unsafe extern "C" fn())),
        ("SetWindowHint", address!(host::host_set_window_hint, unsafe extern "C" fn(c_int, c_int))),
        ("SwapBuffers", address!(host::host_swap_buffers, unsafe extern "C" fn(WindowHandle))),
        ("SwapInterval", address!(host::host_swap_interval, unsafe extern "C" fn(c_int))),
        ("PumpEvents", address!(host::host_pump_events, unsafe extern "C" fn(WindowHandle))),
        ("StopPumping", address!(host::host_stop_pumping, unsafe extern "C" fn())),
        ("StartPumping", address!(host::host_start_pumping, unsafe extern "C" fn())),
    ]
}

/// Write the host's window function addresses into
/// `org.lwjgl.glfw.GLFW$Functions`. Returns the fields that could not be
/// set (empty on success).
///
/// # Safety
/// `env` must be a valid JNI environment on an attached thread.
pub unsafe fn initialize_glfw_functions(env: JNIEnv) -> Vec<String> {
    let mut missing = Vec::new();
    let find_class: unsafe extern "C" fn(JNIEnv, *const c_char) -> JClass = match jni_fn(env, FIND_CLASS) {
        Some(f) => f,
        None => return vec!["FindClass".to_string()],
    };
    let get_field: unsafe extern "C" fn(JNIEnv, JClass, *const c_char, *const c_char) -> *mut c_void =
        match jni_fn(env, GET_STATIC_FIELD_ID) {
            Some(f) => f,
            None => return vec!["GetStaticFieldID".to_string()],
        };
    let set_long: unsafe extern "C" fn(JNIEnv, JClass, *mut c_void, i64) = match jni_fn(env, SET_STATIC_LONG_FIELD) {
        Some(f) => f,
        None => return vec!["SetStaticLongField".to_string()],
    };
    let class_name = c"org/lwjgl/glfw/GLFW$Functions";
    let signature = c"J";
    let class = find_class(env, class_name.as_ptr().cast());
    if class.is_null() {
        clear_exception(env);
        return vec!["org/lwjgl/glfw/GLFW$Functions".to_string()];
    }
    for (name, function) in glfw_functions() {
        let field_name = CStringTmp::new(name);
        let field = get_field(env, class, field_name.as_ptr(), signature.as_ptr());
        if field.is_null() {
            clear_exception(env);
            missing.push(name.to_string());
            continue;
        }
        set_long(env, class, field, function as i64);
    }
    missing
}

/// A small stack-friendly C string builder for field and method names.
struct CStringTmp {
    bytes: [u8; 64],
}

impl CStringTmp {
    fn new(text: &str) -> CStringTmp {
        let mut bytes = [0u8; 64];
        let len = text.len().min(63);
        bytes[..len].copy_from_slice(&text.as_bytes()[..len]);
        CStringTmp { bytes }
    }

    fn as_ptr(&self) -> *const c_char {
        self.bytes.as_ptr().cast()
    }
}

// ---------------------------------------------------------------------------
// The natives: org.lwjgl.glfw.GLFW
// ---------------------------------------------------------------------------

macro_rules! callback_setter {
    ($symbol:ident, $set:ident, $doc:literal) => {
        #[no_mangle]
        pub unsafe extern "C" fn $symbol(_env: JNIEnv, _class: JClass, _window: WindowHandle, callback: usize) -> WindowHandle {
            let previous = host::Bridge::global().callbacks.$set(callback);
            previous as WindowHandle
        }
    };
}

callback_setter!(Java_org_lwjgl_glfw_GLFW_nglfwSetCharCallback, set_char, "char");
callback_setter!(Java_org_lwjgl_glfw_GLFW_nglfwSetCharModsCallback, set_char_mods, "char mods");
callback_setter!(Java_org_lwjgl_glfw_GLFW_nglfwSetCursorEnterCallback, set_cursor_enter, "cursor enter");
callback_setter!(Java_org_lwjgl_glfw_GLFW_nglfwSetCursorPosCallback, set_cursor_pos, "cursor pos");
callback_setter!(Java_org_lwjgl_glfw_GLFW_nglfwSetKeyCallback, set_key, "key");
callback_setter!(Java_org_lwjgl_glfw_GLFW_nglfwSetMouseButtonCallback, set_mouse_button, "mouse button");
callback_setter!(Java_org_lwjgl_glfw_GLFW_nglfwSetScrollCallback, set_scroll, "scroll");

/// `nativeInitializeGLFWNativeBridge()`: hand the component the host's
/// window function addresses.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_GLFW_nativeInitializeGLFWNativeBridge(env: JNIEnv, _class: JClass) {
    let missing = initialize_glfw_functions(env);
    if missing.is_empty() {
        eprintln!("[glbridge] the LWJGL window functions are bound");
    } else {
        eprintln!("[glbridge] could not bind: {}", missing.join(", "));
    }
}

/// `nglfwSetShowingWindow(window)`: the component's bookkeeping of which
/// window is in front; the host has one.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_GLFW_nglfwSetShowingWindow(_env: JNIEnv, _class: JClass, _window: WindowHandle) {}

/// `gwResetEventWait()`: let the game wait for events again.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_GLFW_gwResetEventWait() {
    host::Bridge::global().queue.reset_waiting();
}

/// `gwStopEventWait()`: wake the game for good (it is leaving its loop).
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_GLFW_gwStopEventWait() {
    host::Bridge::global().queue.stop_waiting();
}

/// `gwWaitEvents(timeout, wait)`: block the game thread until input
/// arrives. `wait` false waits forever; `wait` true waits `timeout`
/// seconds. Answers 0 when the caller should poll, 1 on a bad argument.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_GLFW_gwWaitEvents(_env: JNIEnv, _class: JClass, timeout: f64, wait: JBoolean) -> c_int {
    let queue = &host::Bridge::global().queue;
    if wait != 0 {
        if !(timeout.is_finite() && timeout > 0.0) {
            return 1;
        }
        queue.wait(Some(std::time::Duration::from_secs_f64(timeout)));
    } else {
        queue.wait(None);
    }
    0
}

/// `gwPostEmptyEvent()`: wake a waiting game thread; GLFW_TRUE.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_GLFW_gwPostEmptyEvent() -> c_int {
    host::Bridge::global().queue.post_empty();
    1
}

/// `nglfwGetCursorPos(window, xpos, ypos)`: the virtual cursor, written
/// into the game's direct buffers.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_GLFW_nglfwGetCursorPos(env: JNIEnv, _class: JClass, _window: WindowHandle, xpos: JObject, ypos: JObject) {
    let (x, y) = cursor();
    type BufferAddress = unsafe extern "C" fn(JNIEnv, JObject) -> *mut c_void;
    if let Some(address) = unsafe { jni_fn::<BufferAddress>(env, GET_DIRECT_BUFFER_ADDRESS) } {
        for (buffer, value) in [(xpos, x), (ypos, y)] {
            let pointer = address(env, buffer);
            if !pointer.is_null() {
                unsafe { *(pointer as *mut f64) = value };
            }
        }
    }
}

/// `nglfwGetCursorPosA(window, xpos, ypos)`: the array form.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_GLFW_nglfwGetCursorPosA(env: JNIEnv, _class: JClass, _window: WindowHandle, xpos: JArray, ypos: JArray) {
    let (x, y) = cursor();
    type SetDoubleRegion = unsafe extern "C" fn(JNIEnv, JArray, c_int, c_int, *const f64);
    if let Some(set_region) = unsafe { jni_fn::<SetDoubleRegion>(env, SET_DOUBLE_ARRAY_REGION) } {
        set_region(env, xpos, 0, 1, &x);
        set_region(env, ypos, 0, 1, &y);
    }
}

/// `glfwSetCursorPos(window, x, y)`: the game moves the virtual cursor.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_GLFW_glfwSetCursorPos(_env: JNIEnv, _class: JClass, _window: WindowHandle, x: f64, y: f64) {
    let bridge = host::Bridge::global();
    let events = bridge.host.lock().unwrap_or_else(|p| p.into_inner()).touch.set_cursor(x as f32, y as f32);
    for event in events {
        bridge.queue.push(event);
    }
}

fn cursor() -> (f64, f64) {
    let bridge = host::Bridge::global();
    let (x, y) = bridge.host.lock().unwrap_or_else(|p| p.into_inner()).touch.cursor();
    (x as f64, y as f64)
}

// ---------------------------------------------------------------------------
// The natives: org.lwjgl.glfw.CallbackBridge
// ---------------------------------------------------------------------------

/// `nativeSendData(error, type, message)`: the component's own
/// diagnostics, written to the engine log.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_CallbackBridge_nativeSendData(env: JNIEnv, _class: JClass, is_error: JBoolean, kind: c_int, message: JString) {
    let text = read_utf(env, message).unwrap_or_default();
    let tag = if is_error != 0 { "error" } else { "info" };
    eprintln!("[lwjgl {tag} {kind}] {text}");
}

/// `nativeSetInputReady(ready)`: the game is ready to take input.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_CallbackBridge_nativeSetInputReady(_env: JNIEnv, _class: JClass, ready: JBoolean) -> JBoolean {
    host::Bridge::global().host.lock().unwrap_or_else(|p| p.into_inner()).input_ready = ready != 0;
    JNI_TRUE
}

/// `nativeClipboard(mode, bytes)`: the game's clipboard. Copy stores the
/// bytes; paste answers them back as a string (or null when empty).
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_CallbackBridge_nativeClipboard(env: JNIEnv, _class: JClass, mode: c_int, bytes: JArray) -> JString {
    let bridge = host::Bridge::global();
    const CLIPBOARD_COPY: c_int = 2000;
    const CLIPBOARD_PASTE: c_int = 2001;
    match mode {
        CLIPBOARD_COPY => {
            let mut copied = Vec::new();
            if !bytes.is_null() {
                let length: unsafe extern "C" fn(JNIEnv, JArray) -> c_int = match jni_fn(env, GET_ARRAY_LENGTH) {
                    Some(f) => f,
                    None => return std::ptr::null_mut(),
                };
                let elements: unsafe extern "C" fn(JNIEnv, JArray, *mut JBoolean) -> *mut JByte =
                    match jni_fn(env, GET_BYTE_ARRAY_ELEMENTS) {
                        Some(f) => f,
                        None => return std::ptr::null_mut(),
                    };
                let release: unsafe extern "C" fn(JNIEnv, JArray, *mut JByte, c_int) = match jni_fn(env, RELEASE_BYTE_ARRAY_ELEMENTS) {
                    Some(f) => f,
                    None => return std::ptr::null_mut(),
                };
                let count = length(env, bytes).max(0) as usize;
                let data = elements(env, bytes, std::ptr::null_mut());
                if !data.is_null() {
                    copied = std::slice::from_raw_parts(data as *const u8, count).to_vec();
                    // JNI_ABORT: the array was only read.
                    release(env, bytes, data, 2);
                }
            }
            *bridge.clipboard.lock().unwrap_or_else(|p| p.into_inner()) = copied;
            std::ptr::null_mut()
        }
        CLIPBOARD_PASTE => {
            let text = bridge.clipboard.lock().unwrap_or_else(|p| p.into_inner()).clone();
            if text.is_empty() {
                return std::ptr::null_mut();
            }
            let c_text = match std::ffi::CString::new(text) {
                Ok(c) => c,
                Err(_) => return std::ptr::null_mut(),
            };
            match jni_fn::<unsafe extern "C" fn(JNIEnv, *const c_char) -> JString>(env, NEW_STRING_UTF) {
                Some(new_string) => new_string(env, c_text.as_ptr()),
                None => std::ptr::null_mut(),
            }
        }
        _ => std::ptr::null_mut(),
    }
}

/// `nativeSetGrabbing(grabbed)`: the game captured or released the
/// mouse. Grabbed, the finger steers the cursor by relative motion.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_CallbackBridge_nativeSetGrabbing(_env: JNIEnv, _class: JClass, grabbed: JBoolean) {
    let bridge = host::Bridge::global();
    let grabbed = grabbed != 0;
    bridge.host.lock().unwrap_or_else(|p| p.into_inner()).touch.set_grabbed(grabbed);
    bridge.grabbed.store(grabbed, std::sync::atomic::Ordering::Release);
}

/// `nativeSetCursorShape(shape)`: remembered for the shell's cursor.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_glfw_CallbackBridge_nativeSetCursorShape(_env: JNIEnv, _class: JClass, shape: c_int) {
    *host::Bridge::global().cursor_shape.lock().unwrap_or_else(|p| p.into_inner()) = shape;
}

// ---------------------------------------------------------------------------
// The natives: org.lwjgl.opengl.PojavRendererInit
// ---------------------------------------------------------------------------

/// `nativeInitGl4esInternals(provider)`: the component offers the
/// translation library's internals right after the GL library loads.
/// The host leaves the library its own defaults and says so.
#[no_mangle]
pub unsafe extern "C" fn Java_org_lwjgl_opengl_PojavRendererInit_nativeInitGl4esInternals(env: JNIEnv, _class: JClass, provider: JObject) {
    let name = provider_class_name(env, provider);
    eprintln!("[glbridge] gl4es internals offered by {name}; the library keeps its defaults");
}

fn provider_class_name(env: JNIEnv, provider: JObject) -> String {
    type GetClass = unsafe extern "C" fn(JNIEnv, JObject) -> JClass;
    let Some(get_class) = (unsafe { jni_fn::<GetClass>(env, GET_OBJECT_CLASS) }) else {
        return "?".to_string();
    };
    let class = unsafe { get_class(env, provider) };
    if class.is_null() {
        return "?".to_string();
    }
    "org.lwjgl.system.FunctionProvider".to_string()
}

fn read_utf(env: JNIEnv, string: JString) -> Option<String> {
    if string.is_null() {
        return None;
    }
    type GetChars = unsafe extern "C" fn(JNIEnv, JString, *mut JBoolean) -> *const c_char;
    type Release = unsafe extern "C" fn(JNIEnv, JString, *const c_char);
    let get_chars = (unsafe { jni_fn::<GetChars>(env, GET_STRING_UTF_CHARS) })?;
    let release = (unsafe { jni_fn::<Release>(env, RELEASE_STRING_UTF_CHARS) })?;
    let chars = unsafe { get_chars(env, string, std::ptr::null_mut()) };
    if chars.is_null() {
        return None;
    }
    let text = unsafe { std::ffi::CStr::from_ptr(chars) }.to_string_lossy().into_owned();
    unsafe { release(env, string, chars) };
    Some(text)
}

// ---------------------------------------------------------------------------
// RegisterNatives
// ---------------------------------------------------------------------------

/// `JNINativeMethod { name; signature; fnPtr }`.
#[repr(C)]
struct NativeMethod {
    name: *const c_char,
    signature: *const c_char,
    function: *mut c_void,
}

/// Bind every native the component declares. Returns the classes that
/// could not be found or bound (empty on success); a class that is
/// missing just means the component on the classpath is not the one this
/// host was written for, and the engine reports it on the console.
///
/// # Safety
/// `env` must be a valid JNI environment on an attached thread.
pub unsafe fn register_natives(env: JNIEnv) -> Vec<String> {
    let mut problems = Vec::new();
    let find_class: unsafe extern "C" fn(JNIEnv, *const c_char) -> JClass = match jni_fn(env, FIND_CLASS) {
        Some(f) => f,
        None => return vec!["FindClass".to_string()],
    };
    let register: unsafe extern "C" fn(JNIEnv, JClass, *const NativeMethod, c_int) -> c_int = match jni_fn(env, REGISTER_NATIVES) {
        Some(f) => f,
        None => return vec!["RegisterNatives".to_string()],
    };
    for (class_name, methods) in native_tables() {
        let class = find_class(env, class_name.as_ptr());
        if class.is_null() || exception_pending(env) {
            clear_exception(env);
            problems.push(class_name.to_string_lossy().into_owned());
            continue;
        }
        let methods = native_methods(&methods);
        let rc = register(env, class, methods.as_ptr(), methods.len() as c_int);
        if rc != 0 {
            clear_exception(env);
            problems.push(class_name.to_string_lossy().into_owned());
        }
    }
    problems
}

/// A static entry: `(name, signature, address)`; [`native_methods`]
/// turns a table into the `JNINativeMethod` array JNI takes.
pub type NativeEntry = (&'static std::ffi::CStr, &'static std::ffi::CStr, usize);


fn native_methods(entries: &[NativeEntry]) -> Vec<NativeMethod> {
    entries
        .iter()
        .map(|&(name, signature, address)| NativeMethod {
            name: name.as_ptr(),
            signature: signature.as_ptr(),
            function: address as *mut c_void,
        })
        .collect()
}

/// The three classes and every native this host implements, in the
/// component's own signatures.
/// The three classes and their natives, for the contract test.
pub fn native_tables() -> [(&'static std::ffi::CStr, Vec<NativeEntry>); 3] {
    [
    (
        c"org/lwjgl/glfw/GLFW",
        vec![
            (c"nativeInitializeGLFWNativeBridge", c"()V", address!(Java_org_lwjgl_glfw_GLFW_nativeInitializeGLFWNativeBridge, unsafe extern "C" fn(JNIEnv, JClass))),
            (c"nglfwSetCharCallback", c"(JJ)J", address!(Java_org_lwjgl_glfw_GLFW_nglfwSetCharCallback, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle, usize) -> WindowHandle)),
            (c"nglfwSetCharModsCallback", c"(JJ)J", address!(Java_org_lwjgl_glfw_GLFW_nglfwSetCharModsCallback, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle, usize) -> WindowHandle)),
            (c"nglfwSetCursorEnterCallback", c"(JJ)J", address!(Java_org_lwjgl_glfw_GLFW_nglfwSetCursorEnterCallback, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle, usize) -> WindowHandle)),
            (c"nglfwSetCursorPosCallback", c"(JJ)J", address!(Java_org_lwjgl_glfw_GLFW_nglfwSetCursorPosCallback, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle, usize) -> WindowHandle)),
            (c"nglfwSetKeyCallback", c"(JJ)J", address!(Java_org_lwjgl_glfw_GLFW_nglfwSetKeyCallback, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle, usize) -> WindowHandle)),
            (c"nglfwSetMouseButtonCallback", c"(JJ)J", address!(Java_org_lwjgl_glfw_GLFW_nglfwSetMouseButtonCallback, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle, usize) -> WindowHandle)),
            (c"nglfwSetScrollCallback", c"(JJ)J", address!(Java_org_lwjgl_glfw_GLFW_nglfwSetScrollCallback, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle, usize) -> WindowHandle)),
            (c"nglfwSetShowingWindow", c"(J)V", address!(Java_org_lwjgl_glfw_GLFW_nglfwSetShowingWindow, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle))),
            (c"gwResetEventWait", c"()V", address!(Java_org_lwjgl_glfw_GLFW_gwResetEventWait, unsafe extern "C" fn())),
            (c"gwStopEventWait", c"()V", address!(Java_org_lwjgl_glfw_GLFW_gwStopEventWait, unsafe extern "C" fn())),
            (c"gwWaitEvents", c"(DZ)I", address!(Java_org_lwjgl_glfw_GLFW_gwWaitEvents, unsafe extern "C" fn(JNIEnv, JClass, f64, JBoolean) -> c_int)),
            (c"gwPostEmptyEvent", c"()I", address!(Java_org_lwjgl_glfw_GLFW_gwPostEmptyEvent, unsafe extern "C" fn() -> c_int)),
            (c"nglfwGetCursorPos", c"(JLjava/nio/DoubleBuffer;Ljava/nio/DoubleBuffer;)V", address!(Java_org_lwjgl_glfw_GLFW_nglfwGetCursorPos, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle, JObject, JObject))),
            (c"nglfwGetCursorPosA", c"(J[D[D)V", address!(Java_org_lwjgl_glfw_GLFW_nglfwGetCursorPosA, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle, JArray, JArray))),
            (c"glfwSetCursorPos", c"(JDD)V", address!(Java_org_lwjgl_glfw_GLFW_glfwSetCursorPos, unsafe extern "C" fn(JNIEnv, JClass, WindowHandle, f64, f64))),
        ],
    ),
    (
        c"org/lwjgl/glfw/CallbackBridge",
        vec![
            (c"nativeSendData", c"(ZILjava/lang/String;)V", address!(Java_org_lwjgl_glfw_CallbackBridge_nativeSendData, unsafe extern "C" fn(JNIEnv, JClass, JBoolean, c_int, JString))),
            (c"nativeSetInputReady", c"(Z)Z", address!(Java_org_lwjgl_glfw_CallbackBridge_nativeSetInputReady, unsafe extern "C" fn(JNIEnv, JClass, JBoolean) -> JBoolean)),
            (c"nativeClipboard", c"(I[B)Ljava/lang/String;", address!(Java_org_lwjgl_glfw_CallbackBridge_nativeClipboard, unsafe extern "C" fn(JNIEnv, JClass, c_int, JArray) -> JString)),
            (c"nativeSetGrabbing", c"(Z)V", address!(Java_org_lwjgl_glfw_CallbackBridge_nativeSetGrabbing, unsafe extern "C" fn(JNIEnv, JClass, JBoolean))),
            (c"nativeSetCursorShape", c"(I)V", address!(Java_org_lwjgl_glfw_CallbackBridge_nativeSetCursorShape, unsafe extern "C" fn(JNIEnv, JClass, c_int))),
        ],
    ),
    (
        c"org/lwjgl/opengl/PojavRendererInit",
        vec![(c"nativeInitGl4esInternals", c"(Lorg/lwjgl/system/FunctionProvider;)V", address!(Java_org_lwjgl_opengl_PojavRendererInit_nativeInitGl4esInternals, unsafe extern "C" fn(JNIEnv, JClass, JObject)))],
    ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_function_table_names_every_window_function_once() {
        let names: Vec<&str> = glfw_functions().iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            vec![
                "Init",
                "CreateContext",
                "GetCurrentContext",
                "MakeContextCurrent",
                "Terminate",
                "SetWindowHint",
                "SwapBuffers",
                "SwapInterval",
                "PumpEvents",
                "StopPumping",
                "StartPumping",
            ]
        );
        // The host functions are real code addresses.
        for (_, function) in glfw_functions() {
            assert!(function as usize != 0);
        }
    }

    #[test]
    fn the_native_table_covers_the_component_contract() {
        let tables = native_tables();
        let total: usize = tables.iter().map(|(_, methods)| methods.len()).sum();
        assert_eq!(total, 22);
        assert_eq!(tables[0].1.len(), 16);
        assert_eq!(tables[1].1.len(), 5);
        assert_eq!(tables[2].1.len(), 1);
        // Every entry points at a distinct, non-null function.
        let mut addresses: Vec<usize> = tables
            .iter()
            .flat_map(|(_, methods)| methods.iter().map(|m| m.2))
            .collect();
        // And the names match the symbol the JNI spec derives from them.
        assert_eq!(tables[0].1[0].0.to_bytes(), b"nativeInitializeGLFWNativeBridge");
        assert_eq!(tables[0].1[0].1.to_bytes(), b"()V");
        let built = native_methods(&tables[1].1);
        assert_eq!(built.len(), 5);
        assert!(!built[0].name.is_null());
        addresses.sort_unstable();
        addresses.dedup();
        assert_eq!(addresses.len(), 22);
        assert!(addresses.iter().all(|a| *a != 0));
    }

    #[test]
    fn c_string_tmp_truncates_safely() {
        let short = CStringTmp::new("SwapBuffers");
        assert_eq!(unsafe { std::ffi::CStr::from_ptr(short.as_ptr()) }.to_bytes(), b"SwapBuffers");
        let long = CStringTmp::new(&"x".repeat(100));
        assert_eq!(unsafe { std::ffi::CStr::from_ptr(long.as_ptr()) }.to_bytes().len(), 63);
    }
}
