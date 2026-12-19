//! Compatibility shim inside `folamc-screens`: `crate::ui::root::RootView`.
//!
//! The root window shell stays in the binary crate (`src/ui/root.rs`) — it
//! owns the window and swaps the screens. The screens only need its *type*
//! (a `WeakEntity<RootView>` parent handle and the three `open_*` methods),
//! so the shell type is defined here behind a trait-free arrangement: the
//! binary crate re-exports its `RootView` through
//! `folamc_screens::shell::RootViewHolder` — a type-erased callback handle
//! that keeps the screens decoupled from the shell crate.
//!
//! Concretely: `RootView` (binary crate) implements `ScreenHost`; screens
//! store `WeakEntity<dyn ScreenHost>`-equivalent state through
//! `RootHandle`, which erases the concrete type while keeping the three
//! navigation calls.

use gpui_kit::App;

/// The navigation calls the screens make on their host (the root window
/// shell). `RootView` implements this; the screens call it through
/// [`RootHandle`].
pub trait ScreenHost: 'static {
    fn open_mode_select(&mut self, cx: &mut App);
    fn open_login(&mut self, cx: &mut App);
    fn open_java_client(&mut self, cx: &mut App);
}
