// The `#[test]` expansion in `xml/render.rs` nests deeper than the default
// 128-step macro limit (the gpui test macro re-expands its input), which
// broke `cargo test -p folamc-ui-kit` outright.
#![recursion_limit = "1024"]

//! FolaMC's shared Material 3 Expressive widget library.
//!
//! Everything here is app-agnostic: tokens, the canonical widget anatomy,
//! the pill buttons, the nav rail and the embedded launcher assets. The
//! screens (`folamc-screens`) and the shell (`dayz-horizon-m3`) both build
//! on it; it depends on nothing but `gpui-kit`/`gpui-kit-material`.
//!
//! Split into its own crate so widget tweaks never recompile the screens
//! (and vice versa) — release builds of the old single-crate tree took
//! 20+ minutes because everything lived in one compilation unit.

pub mod assets;
pub mod gui;
pub mod scale;
pub mod javasidemenu;
pub mod m3pill;
pub mod splitpill;
pub mod xml;
