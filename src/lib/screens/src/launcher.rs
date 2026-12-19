//! Compatibility shim inside `folamc-screens`: the screens historically
//! address the launcher logic as `crate::launcher::…` (the old single-crate
//! paths). launcher-core is a sibling crate now; this module re-exports it
//! so every screen file compiles unchanged.

pub use launcher_core::*;
