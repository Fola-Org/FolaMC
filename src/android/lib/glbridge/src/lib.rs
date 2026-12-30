//! FolaMC GL bridge — the window host and event surface the mobile Java
//! engine's LWJGL component expects from its launcher.
//!
//! Minecraft: Java Edition on Android runs in-process: the engine loads a
//! JVM and calls the game's `main`. The game's LWJGL has been built for
//! this model — it has no windowing of its own and asks its *host* for
//! everything a window system would provide. This crate is that host:
//!
//! 1. [`egl`] — the EGL display, the window surface backed by the
//!    Android window and the GLES context, kept alive across surface
//!    loss and rebuilds;
//! 2. [`events`] — the input queue the Android shell fills and the game
//!    thread drains, plus the callback slots the game registers;
//! 3. [`input`] — touch and key translation: a virtual cursor, taps,
//!    drags, long-presses and the Android→GLFW key table;
//! 4. [`host`] — the window functions themselves (`Init`, `CreateContext`,
//!    `MakeContextCurrent`, `SwapBuffers`, the event pump, …) as C
//!    functions the component calls through pointers;
//! 5. [`jni_bridge`] — the JNI natives that hand those pointers to the
//!    component and route its cursor, clipboard and grab requests.
//!
//! The crate has no dependencies: EGL and `libandroid` are loaded at run
//! time, so every module but the JNI glue is unit-tested on a desktop.

pub mod egl;
pub mod events;
pub mod input;
pub mod host;
pub mod jni_bridge;

pub use egl::{Display, EglError, PendingWindow, Window};
