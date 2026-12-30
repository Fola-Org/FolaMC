//! JNI bridge surface — how the JVM is created in-process on Android.
//!
//! Android apps cannot `exec()` downloaded binaries, so the only viable
//! hosting model is loading the runtime's `libjvm.so` and creating the JVM
//! through JNI inside our own native library. [`JniBridge`] stays the
//! abstract contract; the platform entry points below are what the game
//! pipeline calls:
//!
//! - [`host_launch`] — arm and run one [`GamePlan`] **on the calling
//!   thread** (the game thread): redirect the process stdout/stderr to
//!   the instance's `logs/engine.log`, `dlopen` the runtime's
//!   `libjvm.so`, `JNI_CreateJavaVM` with the plan's options, then
//!   `FindClass(main).main(String[])` — and block until the game exits.
//! - [`host_stop`] — ask the running VM to halt itself.
//!
//! The function-table indices used here are the JNI spec's
//! `JNINativeInterface` slots (the same hand-rolled approach as
//! `jni.rs`, no `jni` crate): `FindClass` 6, `ExceptionDescribe` 16,
//! `ExceptionClear` 17, `GetStaticMethodID` 113,
//! `CallStaticVoidMethodA` 143, `NewStringUTF` 167, `NewObjectArray`
//! 172, `SetObjectArrayElement` 174, `ExceptionCheck` 228.
//!
//! **Exit behaviour (the honest limitation of the in-process model):**
//! a JVM created through JNI has no launcher to return to — when the
//! game calls `System.exit`, the VM runs its shutdown hooks and exits
//! the *process*, which on Android is the whole app. The launcher
//! activity then restarts through Android's normal task stack (every
//! in-process mobile host behaves this way before its exit hooks).
//! `host_stop` uses the same `System.exit` path deliberately:
//! there is no external process to kill. A dedicated exit hook —
//! intercepting the VM's exit before it reaches libc — is the engine's
//! next bridge phase and will land with the graphics bridge.

#[cfg(target_os = "android")]
use anyhow::{anyhow, bail, Context, Result};
#[cfg(not(target_os = "android"))]
use anyhow::{bail, Result};

use crate::game::GamePlan;
use crate::runtime::JvmSpec;

/// Opaque handle to the Android window surface (`ANativeWindow*`) the
/// renderer will draw into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceHandle(pub usize);

impl SurfaceHandle {
    pub const NONE: SurfaceHandle = SurfaceHandle(0);
}

/// Errors raised while hosting the JVM.
#[derive(Debug)]
pub enum BridgeError {
    /// `libjvm.so` missing or unloadable for the requested bundle.
    LoadRuntime(String),
    /// `JNI_CreateJavaVM` failed (bad args, OOM, unsupported ABI).
    CreateVm(String),
    /// The game process/JVM died; payload carries the last log tail.
    GameDied(String),
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LoadRuntime(e) => write!(f, "failed to load JVM runtime: {e}"),
            Self::CreateVm(e) => write!(f, "failed to create JVM: {e}"),
            Self::GameDied(tail) => write!(f, "game exited: {tail}"),
        }
    }
}

impl std::error::Error for BridgeError {}

/// Host for one running JVM. The desktop launcher uses the same
/// interface with a process-based implementation for parity testing.
pub trait JniBridge {
    /// Create the JVM described by `spec` and attach `surface` for rendering.
    fn start(&mut self, spec: &JvmSpec, surface: SurfaceHandle) -> Result<(), BridgeError>;

    /// True while the game is alive.
    fn is_alive(&self) -> bool;

    /// Stop the JVM (used when the activity is destroyed or the user quits).
    fn stop(&mut self) -> Result<(), BridgeError>;

    /// Latest captured log tail (rendered by the launcher log view).
    fn log_tail(&self, max_lines: usize) -> Vec<String>;
}

// ---------------------------------------------------------------------------
// The platform entry points
// ---------------------------------------------------------------------------

/// Run `plan`'s JVM on this thread until the game exits. On success the
/// game pipeline's session registry is updated before returning.
pub fn host_launch(plan: GamePlan, surface: SurfaceHandle) -> Result<()> {
    platform_launch(plan, surface)
}

/// Ask the running game to halt (see the module doc for what that
/// means on each host).
pub fn host_stop() -> Result<()> {
    platform_stop()
}

// ---------------------------------------------------------------------------
// Android: the real in-process JVM host
// ---------------------------------------------------------------------------

#[cfg(target_os = "android")]
pub(crate) mod platform {
    use super::*;
    use std::ffi::{CStr, CString};
    use std::os::raw::{c_char, c_int, c_void};
    use std::sync::OnceLock;

    // -- libc surface (linked against bionic) ------------------------------

    const RTLD_NOW: c_int = 0x2;
    const O_WRONLY: c_int = 0x1;
    const O_CREAT: c_int = 0x40;
    const O_APPEND: c_int = 0x400;

    #[allow(non_snake_case)]
    mod libc_ffi {
        use std::os::raw::{c_char, c_int, c_void};

        extern "C" {
            pub fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
            pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
            pub fn dlerror() -> *const c_char;
            pub fn setenv(name: *const c_char, value: *const c_char, overwrite: c_int) -> c_int;
            pub fn open(path: *const c_char, oflag: c_int, ...) -> c_int;
            pub fn dup2(fildes: c_int, fildes2: c_int) -> c_int;
            pub fn close(fildes: c_int) -> c_int;
        }
    }

    // -- JNI types (opaque pointers) ----------------------------------------

    type JNIEnv = *mut c_void; // JNIEnv*
    type JClass = *mut c_void;
    type JMethodId = *mut c_void;
    type JString = *mut c_void;
    type JObjectArray = *mut c_void;
    type JavaVM = *mut c_void; // JavaVM*

    /// `JNINativeInterface` slot of each call the host makes.
    const FIND_CLASS: usize = 6;
    const EXCEPTION_DESCRIBE: usize = 16;
    const EXCEPTION_CLEAR: usize = 17;
    const GET_STATIC_METHOD_ID: usize = 113;
    const CALL_STATIC_VOID_METHOD_A: usize = 143;
    const NEW_STRING_UTF: usize = 167;
    const NEW_OBJECT_ARRAY: usize = 172;
    const SET_OBJECT_ARRAY_ELEMENT: usize = 174;
    const EXCEPTION_CHECK: usize = 228;

    /// JNI version 1.8 — every bundled runtime speaks it.
    const JNI_VERSION_1_8: i32 = 0x0001_0008;

    /// `JavaVMOption { char* optionString; void* extraInfo; }` — 16 bytes.
    #[repr(C)]
    struct JavaVMOption {
        option_string: *mut c_char,
        extra_info: *mut c_void,
    }

    /// `JavaVMInitArgs { jint version; jint nOptions; JavaVMOption*
    /// options; jboolean ignoreUnrecognized; }` — 24 bytes (padded).
    #[repr(C)]
    struct JavaVMInitArgs {
        version: i32,
        n_options: i32,
        options: *mut JavaVMOption,
        ignore_unrecognized: u8,
        _pad: [u8; 7],
    }

    /// `jvalue` — the 8-byte union every `*MethodA` call takes.
    #[repr(C)]
    #[derive(Clone, Copy)]
    union JValue {
        l: *mut c_void,
        _jint: i32,
        _jlong: i64,
    }

    // The running VM (for `host_stop`). Raw JNI handles are neither
    // `Send` nor `Sync`, so they ride in a wrapper whose safety contract
    // is exactly this static's usage: written once by `launch` on the
    // game thread, read afterwards by `stop` — which attaches its own
    // thread through the VM's own JNI table before dereferencing
    // anything. The pointers never migrate anywhere else.
    struct RunningVm {
        vm: JavaVM,
        env: *mut c_void,
    }
    unsafe impl Send for RunningVm {}
    unsafe impl Sync for RunningVm {}

    static RUNNING_VM: OnceLock<RunningVm> = OnceLock::new();

    /// One function off the JNI table.
    ///
    /// # Safety
    /// `slot` must name a function whose ABI matches `F`.
    unsafe fn jni_fn<F>(env: JNIEnv, slot: usize) -> Option<F>
    where
        F: Copy,
    {
        // env -> struct { const JNINativeInterface* functions; ... }
        let table = *(env as *mut *const c_void);
        let fptr = *(table as *const *const c_void).add(slot);
        if fptr.is_null() {
            return None;
        }
        Some(unsafe { std::mem::transmute_copy::<*const c_void, F>(&fptr) })
    }

    /// The whole launch, on this thread. See the module doc.
    pub fn launch(plan: GamePlan, surface: SurfaceHandle) -> Result<()> {
        let spec = &plan.spec;
        redirect_stdout_stderr(&plan.logs_dir.join("engine.log"))?;
        apply_env(spec)?;
        let vm_and_env = create_vm(spec)?;
        let (vm, env) = vm_and_env;
        let _ = RUNNING_VM.set(RunningVm { vm, env });
        // The window itself reaches the bridge through `game_set_surface`
        // (the activity hands the surface over); nothing to pass here.
        let _ = surface;
        // Bind the window host before any game class initializes: the
        // LWJGL component's natives resolve to this library wherever it
        // was loaded from.
        bind_glbridge(env);

        crate::game::report_game_running();
        let exit = run_main(env, spec);
        let _ = RUNNING_VM.get();

        match exit {
            Ok(()) => {
                crate::game::report_game_exit("the game exited");
                Ok(())
            }
            Err(e) => {
                crate::game::report_game_exit(&format!("the game died: {e}"));
                Err(anyhow!("the game died: {e}"))
            }
        }
    }

    /// Redirect fd 1 + 2 into `path` (append) — the JVM's own logging
    /// and every `System.out`/uncaught stack lands there.
    fn redirect_stdout_stderr(path: &std::path::Path) -> Result<()> {
        let c_path = CString::new(path.to_string_lossy().as_bytes())
            .context("the log path is not a C string")?;
        unsafe {
            let fd = libc_ffi::open(c_path.as_ptr(), O_WRONLY | O_CREAT | O_APPEND, 0o644);
            if fd < 0 {
                bail!("cannot open the engine log {}", path.display());
            }
            if libc_ffi::dup2(fd, 1) < 0 || libc_ffi::dup2(fd, 2) < 0 {
                libc_ffi::close(fd);
                bail!("cannot redirect stdout/stderr to the engine log");
            }
            if fd > 2 {
                libc_ffi::close(fd);
            }
        }
        Ok(())
    }

    /// `setenv` the plan's renderer + user overrides, plus the loader
    /// path the runtime's own NEEDED libraries resolve through.
    fn apply_env(spec: &JvmSpec) -> Result<()> {
        let mut pairs: Vec<(String, String)> = spec.env.clone();
        // The libjvm.so's NEEDED siblings (libjava.so, libjli.so…)
        // live under the runtime's arch slot; bionic resolves them from
        // LD_LIBRARY_PATH when the caller's directory has no RUNPATH.
        if let Some(home) = spec
            .options
            .properties
            .iter()
            .find(|(k, _)| k == "java.home")
            .map(|(_, v)| v.clone())
        {
            let slot = if cfg!(target_arch = "aarch64") {
                "aarch64"
            } else {
                "arm"
            };
            // Then the engine's own libraries: the LWJGL bionic natives
            // and the translation shims, so `liblwjgl.so` and
            // `libgl4es_114.so` resolve by name when the game loads them.
            let mut lib_path =
                format!("{home}/lib/{slot}:{home}/lib");
            for dir in [&spec.natives_dir, &spec.renderers_dir] {
                if !dir.is_empty() {
                    lib_path.push(':');
                    lib_path.push_str(dir);
                }
            }
            pairs.insert(0, ("LD_LIBRARY_PATH".into(), lib_path));
        }
        for (key, value) in pairs {
            let c_key = CString::new(key.as_bytes()).context("env key not a C string")?;
            let c_value = CString::new(value.as_bytes()).context("env value not a C string")?;
            unsafe {
                if libc_ffi::setenv(c_key.as_ptr(), c_value.as_ptr(), 1) != 0 {
                    bail!("setenv {key} failed");
                }
            }
        }
        Ok(())
    }

    /// dlopen the runtime's `libjvm.so` and `JNI_CreateJavaVM` with the
    /// spec's options. Returns `(JavaVM*, JNIEnv*)` — the calling thread
    /// is the game thread.
    fn create_vm(spec: &JvmSpec) -> Result<(JavaVM, JNIEnv)> {
        let java_home = spec
            .options
            .properties
            .iter()
            .find(|(k, _)| k == "java.home")
            .map(|(_, v)| v)
            .cloned()
            .ok_or_else(|| anyhow!("the spec carries no java.home"))?;
        let slot = if cfg!(target_arch = "aarch64") {
            "aarch64"
        } else {
            "arm"
        };
        let jvm_so = std::path::Path::new(&java_home)
            .join("lib")
            .join(slot)
            .join("server")
            .join("libjvm.so");
        anyhow::ensure!(
            jvm_so.is_file(),
            "the runtime has no libjvm.so for this ABI at {}",
            jvm_so.display()
        );
        let c_jvm = CString::new(jvm_so.to_string_lossy().as_bytes()).unwrap();
        unsafe {
            let handle = libc_ffi::dlopen(c_jvm.as_ptr(), RTLD_NOW);
            if handle.is_null() {
                let err = libc_ffi::dlerror();
                let msg = if err.is_null() {
                    "unknown dlopen failure".to_string()
                } else {
                    CStr::from_ptr(err).to_string_lossy().into_owned()
                };
                bail!("cannot load {}: {msg}", jvm_so.display());
            }
            let create_name = c"JNI_CreateJavaVM";
            let create: unsafe extern "C" fn(
                *mut JavaVM,
                *mut JNIEnv,
                *mut c_void,
            ) -> c_int = {
                let sym = libc_ffi::dlsym(handle, create_name.as_ptr());
                if sym.is_null() {
                    bail!(
                        "{} carries no JNI_CreateJavaVM — not a JVM runtime",
                        jvm_so.display()
                    );
                }
                std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut JavaVM, *mut JNIEnv, *mut c_void) -> c_int>(sym)
            };

            // The option list: -D properties, heap, GC, the user's args.
            let mut cstrings: Vec<CString> = Vec::new();
            for (key, value) in &spec.options.properties {
                cstrings.push(CString::new(format!("-D{key}={value}").as_bytes())?);
            }
            if spec.options.initial_heap.0 > 0 {
                cstrings.push(CString::new(
                    format!("-Xms{}", spec.options.initial_heap).as_bytes(),
                )?);
            }
            if spec.options.max_heap.0 > 0 {
                cstrings.push(CString::new(
                    format!("-Xmx{}", spec.options.max_heap).as_bytes(),
                )?);
            }
            if !spec.options.gc.is_empty() {
                cstrings.push(CString::new(
                    format!("-XX:+Use{}GC", gc_title_case(&spec.options.gc)).as_bytes(),
                )?);
            }
            cstrings.push(CString::new(b"-Dfile.encoding=UTF-8".as_slice())?);
            // Where LWJGL's own `System.loadLibrary` looks: the bionic
            // natives and the translation shims (bionic also resolves them
            // through LD_LIBRARY_PATH, set above — both, so neither path
            // through the loader can miss).
            if !spec.natives_dir.is_empty() || !spec.renderers_dir.is_empty() {
                let libraries = [&spec.natives_dir, &spec.renderers_dir]
                    .iter()
                    .filter(|d| !d.is_empty())
                    .map(|d| d.as_str())
                    .collect::<Vec<_>>()
                    .join(":");
                cstrings.push(CString::new(format!("-Djava.library.path={libraries}").as_bytes())?);
            }
            let mut options: Vec<JavaVMOption> = cstrings
                .iter()
                .map(|c| JavaVMOption {
                    option_string: c.as_ptr() as *mut c_char,
                    extra_info: std::ptr::null_mut(),
                })
                .collect();
            // (the CStrings must outlive the call — they do: the vec
            // above is still alive here, and `options` borrows from it.)

            let args = JavaVMInitArgs {
                version: JNI_VERSION_1_8,
                n_options: options.len() as i32,
                options: options.as_mut_ptr(),
                ignore_unrecognized: 1, // JNI_TRUE
                _pad: [0; 7],
            };

            let mut vm: JavaVM = std::ptr::null_mut();
            let mut env: JNIEnv = std::ptr::null_mut();
            let rc = create(&mut vm, &mut env, &args as *const JavaVMInitArgs as *mut c_void);
            if rc != 0 {
                bail!("JNI_CreateJavaVM failed with code {rc}");
            }
            if vm.is_null() || env.is_null() {
                bail!("JNI_CreateJavaVM returned null handles");
            }
            Ok((vm, env))
        }
    }

    /// Hand the game's LWJGL component its natives. `RegisterNatives`
    /// binds every native the GL bridge implements to the three classes
    /// that declare them, before those classes initialize — so the
    /// binding never depends on the library being found by name.
    fn bind_glbridge(env: JNIEnv) {
        let problems = unsafe { folamc_glbridge::jni_bridge::register_natives(env) };
        if problems.is_empty() {
            eprintln!("[folamc] the LWJGL window host is bound (GLFW, CallbackBridge, renderer hook)");
        } else {
            eprintln!(
                "[folamc] the LWJGL window host could not bind: {} — is the patched LWJGL component first on the classpath?",
                problems.join(", ")
            );
        }
    }

    /// `-XX:+Use{gc}` capitalisation: "g1" → "G1", "zgc" → "Z".
    fn gc_title_case(gc: &str) -> String {
        let mut out = String::with_capacity(gc.len());
        for (i, ch) in gc.chars().enumerate() {
            out.push(if i == 0 { ch.to_ascii_uppercase() } else { ch.to_ascii_lowercase() });
        }
        out
    }

    /// Find the main class, arm `main(String[])` and call it. Blocks for
    /// the whole game.
    fn run_main(env: JNIEnv, spec: &JvmSpec) -> Result<()> {
        unsafe {
            let find_class: unsafe extern "C" fn(JNIEnv, *const c_char) -> JClass =
                jni_fn(env, FIND_CLASS).ok_or_else(|| anyhow!("FindClass missing"))?;
            let get_static: unsafe extern "C" fn(
                JNIEnv,
                JClass,
                *const c_char,
                *const c_char,
            ) -> JMethodId =
                jni_fn(env, GET_STATIC_METHOD_ID).ok_or_else(|| anyhow!("GetStaticMethodID missing"))?;
            let new_string: unsafe extern "C" fn(JNIEnv, *const c_char) -> JString =
                jni_fn(env, NEW_STRING_UTF).ok_or_else(|| anyhow!("NewStringUTF missing"))?;
            let new_array: unsafe extern "C" fn(
                JNIEnv,
                i32,
                JClass,
                *mut c_void,
            ) -> JObjectArray =
                jni_fn(env, NEW_OBJECT_ARRAY).ok_or_else(|| anyhow!("NewObjectArray missing"))?;
            let set_element: unsafe extern "C" fn(JNIEnv, JObjectArray, i32, *mut c_void) =
                jni_fn(env, SET_OBJECT_ARRAY_ELEMENT)
                    .ok_or_else(|| anyhow!("SetObjectArrayElement missing"))?;
            let call_main: unsafe extern "C" fn(JNIEnv, JClass, JMethodId, *const JValue) =
                jni_fn(env, CALL_STATIC_VOID_METHOD_A)
                    .ok_or_else(|| anyhow!("CallStaticVoidMethodA missing"))?;
            let exception_check: unsafe extern "C" fn(JNIEnv) -> u8 =
                jni_fn(env, EXCEPTION_CHECK).ok_or_else(|| anyhow!("ExceptionCheck missing"))?;
            let exception_describe: unsafe extern "C" fn(JNIEnv) =
                jni_fn(env, EXCEPTION_DESCRIBE)
                    .ok_or_else(|| anyhow!("ExceptionDescribe missing"))?;
            let exception_clear: unsafe extern "C" fn(JNIEnv) =
                jni_fn(env, EXCEPTION_CLEAR).ok_or_else(|| anyhow!("ExceptionClear missing"))?;

            let c_main = CString::new(spec.main_class.as_bytes())
                .context("the main class is not a C string")?;
            let class = find_class(env, c_main.as_ptr());
            if class.is_null() {
                exception_describe(env);
                exception_clear(env);
                bail!("the main class {} could not be loaded", spec.main_class);
            }
            let c_name = c"main";
            let c_sig = c"([Ljava/lang/String;)V";
            let method = get_static(env, class, c_name.as_ptr(), c_sig.as_ptr());
            if method.is_null() {
                exception_describe(env);
                exception_clear(env);
                bail!("{} has no static main(String[])", spec.main_class);
            }

            // java/lang/String[] for the args.
            let c_string_class = c"java/lang/String";
            let string_class = find_class(env, c_string_class.as_ptr());
            if string_class.is_null() {
                bail!("java/lang.String could not be loaded");
            }
            let array = new_array(
                env,
                spec.game_args.len() as i32,
                string_class,
                std::ptr::null_mut(),
            );
            for (index, arg) in spec.game_args.iter().enumerate() {
                let c_arg = CString::new(arg.as_bytes())?;
                let java_arg = new_string(env, c_arg.as_ptr());
                set_element(env, array, index as i32, java_arg);
            }

            let values = [JValue { l: array as *mut c_void }];
            call_main(env, class, method, values.as_ptr());

            if exception_check(env) != 0 {
                exception_describe(env);
                exception_clear(env);
                bail!("the game threw an uncaught exception");
            }
            Ok(())
        }
    }

    /// Stop: `System.exit(0)` through the running VM. See the module
    /// doc — this exits the app process with the game.
    pub fn stop() -> Result<()> {
        let Some(running) = RUNNING_VM.get() else {
            bail!("no JVM is running");
        };
        let vm = running.vm;
        unsafe {
            // Attach this thread (the caller is not the game thread).
            // JavaVM -> JNIInvokeInterface { reserved x3, fns... }
            let table = *(vm as *mut *const c_void);
            let attach: unsafe extern "C" fn(JavaVM, *mut JNIEnv, *mut c_void) -> c_int = {
                let fptr = *(table as *const *const c_void).add(3); // AttachCurrentThread
                std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(JavaVM, *mut JNIEnv, *mut c_void) -> c_int,
                >(fptr as *mut c_void)
            };
            let mut env: JNIEnv = std::ptr::null_mut();
            let args = std::ptr::null_mut();
            let rc = attach(vm, &mut env, args);
            if rc != 0 || env.is_null() {
                bail!("cannot attach to the running JVM (rc {rc})");
            }

            let find_class: unsafe extern "C" fn(JNIEnv, *const c_char) -> JClass =
                jni_fn(env, FIND_CLASS).ok_or_else(|| anyhow!("FindClass missing"))?;
            let get_static: unsafe extern "C" fn(
                JNIEnv,
                JClass,
                *const c_char,
                *const c_char,
            ) -> JMethodId = jni_fn(env, GET_STATIC_METHOD_ID)
                .ok_or_else(|| anyhow!("GetStaticMethodID missing"))?;
            let call_main: unsafe extern "C" fn(JNIEnv, JClass, JMethodId, *const JValue) =
                jni_fn(env, CALL_STATIC_VOID_METHOD_A)
                    .ok_or_else(|| anyhow!("CallStaticVoidMethodA missing"))?;

            let c_system = c"java/lang/System";
            let class = find_class(env, c_system.as_ptr());
            if class.is_null() {
                bail!("java/lang.System could not be loaded");
            }
            let c_name = c"exit";
            let c_sig = c"(I)V";
            let method = get_static(env, class, c_name.as_ptr(), c_sig.as_ptr());
            let code = [JValue { _jint: 0 }];
            call_main(env, class, method, code.as_ptr());
            Ok(())
        }
    }
}

#[cfg(target_os = "android")]
use platform as platform_impl;

// ---------------------------------------------------------------------------
// Host (desktop / test): the JVM-creating bridge is Android-only; the
// pure logic around it (spec building, sessions, renderer table) is what
// the host tests exercise.
// ---------------------------------------------------------------------------

#[cfg(not(target_os = "android"))]
pub(crate) mod platform {
    use super::*;
    use crate::bridge::{BridgeError, JniBridge};

    /// A host-side stand-in that answers the trait with the documented
    /// "Android-only" error — the parity tests use it to pin the
    /// contract without a device. (Not constructed outside tests, but it
    /// is the documented host shape of the trait.)
    #[allow(dead_code)]
    pub struct HostStub;

    impl JniBridge for HostStub {
        fn start(&mut self, _spec: &JvmSpec, _surface: SurfaceHandle) -> Result<(), BridgeError> {
            Err(BridgeError::LoadRuntime(
                "the in-process JVM bridge only exists on Android".into(),
            ))
        }

        fn is_alive(&self) -> bool {
            false
        }

        fn stop(&mut self) -> Result<(), BridgeError> {
            Err(BridgeError::GameDied("no game is running".into()))
        }

        fn log_tail(&self, _max_lines: usize) -> Vec<String> {
            Vec::new()
        }
    }

    pub fn launch(_plan: GamePlan, _surface: SurfaceHandle) -> Result<()> {
        bail!("the engine's in-process JVM host only exists on Android builds")
    }

    pub fn stop() -> Result<()> {
        bail!("the engine's in-process JVM host only exists on Android builds")
    }
}

#[cfg(not(target_os = "android"))]
use platform as platform_impl;

fn platform_launch(plan: GamePlan, surface: SurfaceHandle) -> Result<()> {
    platform_impl::launch(plan, surface)
}

fn platform_stop() -> Result<()> {
    platform_impl::stop()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{JvmOptions, JreRuntime, MemorySize};

    fn spec() -> JvmSpec {
        JvmSpec {
            runtime: JreRuntime {
                bundle_id: "jre-21".into(),
                version: "21".into(),
            },
            options: JvmOptions {
                initial_heap: MemorySize::mib(1024),
                max_heap: MemorySize::mib(2048),
                gc: "g1".into(),
                properties: vec![("java.class.path".into(), "/x/a.jar:/x/b.jar".into())],
            },
            classpath: vec!["/x/a.jar".into(), "/x/b.jar".into()],
            natives_dir: "/x/natives".into(),
            renderers_dir: "/x/renderers".into(),
            main_class: "net.minecraft.client.main.Main".into(),
            game_args: vec!["--username".into(), "Steve".into()],
            env: vec![("LIBGL_ES".into(), "2".into())],
        }
    }

    /// On a desktop host the bridge refuses with the documented error,
    /// not a crash — the contract the session flow relies on.
    #[test]
    #[cfg(not(target_os = "android"))]
    fn host_refuses_the_android_only_bridge() {
        let mut bridge = crate::bridge::platform::HostStub;
        let err = bridge.start(&spec(), SurfaceHandle(0)).unwrap_err();
        assert!(err.to_string().contains("Android"));
        assert!(!bridge.is_alive());
        let stopped = bridge.stop().unwrap_err();
        assert!(stopped.to_string().contains("no game"));
    }

    /// The GC tag capitalises the way the -XX flag needs.
    #[test]
    #[cfg(target_os = "android")]
    fn gc_title_casing() {
        assert_eq!(platform::gc_title_case("g1"), "G1");
        assert_eq!(platform::gc_title_case("zgc"), "Zgc");
    }
}
