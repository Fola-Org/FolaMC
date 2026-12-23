//! The wizard pages and the shared page anatomy (bouncy entrances, centered
//! content column).
//!
//! Every page is its own module; `render` dispatches the shell's `Page` to
//! it, and pages that arrive in later commits show a quiet M3 placeholder
//! card so the shell ships compilable.

use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use folamc_ui_kit::gui::role_icon;
use folamc_ui_kit::gui::widgets::m3_type;

use crate::assets::Page;
use crate::installer::InstallerView;

pub mod install_type;
pub mod version;
pub mod welcome;

/// Wrap a page fragment in the M3 Expressive **bouncy** entrance: a
/// 600 ms slide-up + fade whose curve (`0.34,1.56,0.28,1.00`) overshoots
/// past its rest point and settles — the jelly landing the M3E spec calls
/// "bouncy spatial". Keyed per surface, so it plays on mount only.
pub fn page_enter(id: &'static str, child: impl IntoElement) -> AnyElement {
    let token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
    let anim = Animation::new(std::time::Duration::from_millis(token.duration_ms))
        .with_easing(folamc_ui_kit::xml::motion::easing(token));
    div()
        .id(id)
        .w_full()
        .with_animation(id, anim, move |el, delta| {
            el.opacity(delta.clamp(0.0, 1.0)).mt(px(16.0 * (1.0 - delta)))
        })
        .child(child)
        .into_any_element()
}

/// The shared page body: horizontal Material inset (24dp) and a full-width
/// column, above the navigation bar.
pub fn page_body(child: impl IntoElement) -> Div {
    div()
        .w_full()
        .h_full()
        .px(px(24.0))
        .py(px(18.0))
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(child)
}

/// The M3 headline + supporting line every page opens with.
pub fn page_header(title: &str, supporting: &str) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            m3_type(div(), TypeRole::HeadlineSmall)
                .text_color(color(ColorRole::ON_SURFACE))
                .child(title.to_string()),
        )
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(supporting.to_string()),
        )
}

/// Placeholder card for pages that land in a later commit.
fn placeholder(label: &str, icon: &str) -> AnyElement {
    div()
        .flex_1()
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            MaterialCard::new("installer-placeholder", CardVariant::Filled)
                .rounded(px(20.0))
                .w_full()
                .child(
                    div()
                        .p(px(24.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .size(px(52.0))
                                .rounded(px(18.0))
                                .bg(color(ColorRole::SECONDARY_CONTAINER))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(role_icon(icon, 26.0, ColorRole::ON_SECONDARY_CONTAINER)),
                        )
                        .child(
                            m3_type(div(), TypeRole::TitleMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(label.to_string()),
                        ),
                ),
        )
        .into_any_element()
}

/// Dispatch the shell's page to its module.
pub fn render(
    page: Page,
    view: &mut InstallerView,
    window: &mut Window,
    cx: &mut Context<InstallerView>,
) -> AnyElement {
    match page {
        Page::Welcome => welcome::render(cx),
        Page::InstallType => install_type::render(view, window, cx),
        Page::Version => version::render(view, cx),
        Page::Progress => placeholder("Installing FolaMC", "progress_activity"),
        Page::Final => placeholder("Setup complete", "check_circle"),
    }
}

/// Pages with live work (browse pickers, fetches, the install) report
/// whether the frame loop should keep running.
pub fn tick(
    view: &mut InstallerView,
    window: &mut Window,
    cx: &mut Context<InstallerView>,
) -> bool {
    match view.page {
        Page::Version => view.tick_version(window, cx),
        Page::Progress => view.tick_progress(window, cx),
        _ => false,
    }
}
