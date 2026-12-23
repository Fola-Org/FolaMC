//! The wizard shell: a banner pinned to the top of the locked 400x600
//! window, the page content in the middle, and the navigation bar at the
//! bottom.
//!
//! Pages enter on the M3 Expressive *bouncy* tier (`EXPRESSIVE_BOUNCY_SPATIAL`
//! — the same token the launcher's Home hero and notice banners use), so
//! every screen change slides in with a visible jelly overshoot instead of
//! snapping. The buttons themselves are the kit's `MaterialButton`, whose
//! pressed-shape morph + pointer ripple are the M3E bouncy button voice.

use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;

use crate::assets::{self, Page};
use crate::pages;

/// The banner's on-window height. The PNGs are 1024x512 (2:1) and the
/// window is 400 wide — 400x200 keeps the exact banner aspect.
const BANNER_H: f32 = 200.0;

pub struct InstallerView {
    /// The visible wizard page.
    page: Page,
}

impl InstallerView {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            page: Page::Welcome,
        }
    }

    /// Navigate to a page; page-enter animations re-run because the old
    /// page's elements unmount (new subtrees, new animation instances).
    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            cx.notify();
        }
    }

    fn cancel(&mut self, _cx: &mut Context<Self>) {
        // Cancel always ends the wizard without installing anything.
        _cx.quit();
    }
}

impl Render for InstallerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Pages later in the wizard (progress rings, fetch spinners) ask for
        // frames through `tick`; the shell only forwards the request.
        if pages::needs_animation_frame(self.page, cx) {
            window.request_animation_frame();
            cx.notify();
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE))
            // The 1024x512 page banner, edge to edge at the top.
            .child(
                div()
                    .w_full()
                    .h(px(BANNER_H))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .child(
                        img(assets::banner_uri(self.page))
                            .w_full()
                            .h_full()
                            .object_fit(ObjectFit::Cover),
                    ),
            )
            // The page body fills the rest.
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(pages::render(self.page, cx)),
            )
            .child(self.render_nav(cx))
    }
}

impl InstallerView {
    /// The bottom navigation bar. The spec pins each page's buttons:
    /// Welcome → Cancel + Next; InstallType/Version → Cancel + Back + Next;
    /// Progress → none (the wizard is busy); Final → Done only.
    fn render_nav(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div()
            .w_full()
            .flex_shrink_0()
            .px(px(16.0))
            .pt(px(10.0))
            .pb(px(14.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0));

        // The trailing primary action, right-aligned; the quiet Cancel sits
        // on the left edge. Both enter on the bouncy spring with the page.
        let (cancel_label, has_back, primary): (&str, bool, (&str, ButtonVariant)) = match self.page
        {
            Page::Welcome => ("Cancel", false, ("Next", ButtonVariant::Filled)),
            Page::InstallType => ("Cancel", true, ("Next", ButtonVariant::Filled)),
            Page::Version => ("Cancel", true, ("Next", ButtonVariant::Filled)),
            // The wizard is working — no navigation while it runs.
            Page::Progress => return div().h(px(0.0)).into_any_element(),
            Page::Final => ("", false, ("Done", ButtonVariant::Filled)),
        };

        if !cancel_label.is_empty() {
            row = row.child(
                material_button("installer-cancel", ButtonVariant::Text)
                    .child(cancel_label.to_string())
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
            );
        }
        row = row.child(div().flex_1());
        if has_back {
            row = row.child(
                material_button("installer-back", ButtonVariant::Text)
                    .child("Back")
                    .on_click(cx.listener(|this, _, _, cx| match this.page {
                        Page::InstallType => this.go(Page::Welcome, cx),
                        Page::Version => this.go(Page::InstallType, cx),
                        _ => {}
                    })),
            );
        }
        let (label, variant) = primary;
        row = row.child(
            material_button("installer-primary", variant)
                .child(label.to_string())
                .on_click(cx.listener(|this, _, _, cx| match this.page {
                    Page::Welcome => this.go(Page::InstallType, cx),
                    Page::InstallType => this.go(Page::Version, cx),
                    Page::Version => this.go(Page::Progress, cx),
                    Page::Final => this.cancel(cx),
                    Page::Progress => {}
                })),
        );

        pages::page_enter("installer-nav-enter", row)
    }
}
