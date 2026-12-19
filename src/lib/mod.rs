//! Shared component library.
//!
//! Everything reusable lives here, ALWAYS in its own folder
//! (`lib/<component>/`) — never a loose `.rs` file directly in `lib/`.
//! Components may depend on the launcher logic (`crate::launcher::…`) and
//! the window shell (`crate::ui::root`), but not the other way around.
//!
//! Components:
//! The widget library (`assets`, `gui`, `m3pill`, `splitpill`,
//! `javasidemenu`) lives in the `folamc-ui-kit` crate and the screens
//! (`loginscreen`, `modeselect`, `javaclient`) in `folamc-screens`; this
//! module re-exports both so the shell's `crate::lib::…` paths keep
//! working. The binary crate itself only owns `main` / `app` / the root
//! window shell, which is why full builds finish in a fraction of the
//! old single-crate time.

// The widget library lives in `folamc-ui-kit`, the screens in
// `folamc-screens`; these shims keep every historical
// `crate::lib::<module>::…` path (root.rs, app.rs) resolving unchanged.
#[allow(unused_imports)]
pub use folamc_ui_kit::{assets, gui, javasidemenu, m3pill, splitpill};

pub use folamc_screens::javaclient;
pub use folamc_screens::loginscreen;
pub use folamc_screens::modeselect;
