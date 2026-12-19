//! The screens' host navigation handle.
//!
//! The screens historically held `WeakEntity<RootView>` (the binary
//! crate's window shell) and called `open_mode_select` / `open_login` /
//! `open_java_client` on it. With the screens in their own crate that
//! would be a dependency cycle — so the shell hands each screen a
//! [`RootNav`]: three boxed closures registered once at startup. The
//! screens call it; the shell decides what actually happens.

use std::sync::Arc;

use gpui_kit::App;

/// The three navigation jumps the screens can make.
#[derive(Clone)]
pub struct RootNav {
    pub open_mode_select: Arc<dyn Fn(&mut App) + Send + Sync>,
    pub open_login: Arc<dyn Fn(&mut App) + Send + Sync>,
    pub open_java_client: Arc<dyn Fn(&mut App) + Send + Sync>,
}

impl RootNav {
    pub fn open_mode_select(&self, cx: &mut App) {
        (self.open_mode_select)(cx);
    }

    pub fn open_login(&self, cx: &mut App) {
        (self.open_login)(cx);
    }

    pub fn open_java_client(&self, cx: &mut App) {
        (self.open_java_client)(cx);
    }
}
