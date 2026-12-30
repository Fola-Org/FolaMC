//! Material 3 Expressive Split Button — two independent `MaterialButton`
//! segments separated by a 2dp gap (M3 Expressive spec: connected gap is
//! always 2dp at every size). No seam line, no fused capsule.
//!
//! Layout: `( ⌄ )  2px  ( + Create an instance )`

use crate::scale::sx;
use gpui_kit::*;
use gpui_kit_material::prelude::{material_button, ButtonVariant};

#[allow(dead_code)]
pub fn rgba_hex(hex: u32, alpha: f32) -> Rgba {
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    rgba((hex << 8) | a)
}

#[allow(dead_code)]
pub fn split_pill<T: 'static>(
    id_drop: &'static str,
    id_main: &'static str,
    bg: u32,
    fg: u32,
    height: f32,
    drop_content: impl IntoElement,
    main_content: impl IntoElement,
    on_drop: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    on_main: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    cx: &mut Context<T>,
) -> AnyElement {
    let drop_btn = material_button(id_drop, ButtonVariant::Filled)
        .child(drop_content)
        .bg(rgba_hex(bg, 1.0))
        .text_color(rgba_hex(fg, 1.0))
        .w(px(height + 2.0))
        .h(px(height))
        .on_click(cx.listener(
            move |this: &mut T, _: &ClickEvent, window: &mut Window, cx: &mut Context<T>| {
                on_drop(this, window, cx);
            },
        ));

    let main_btn = material_button(id_main, ButtonVariant::Filled)
        .child(main_content)
        .bg(rgba_hex(bg, 1.0))
        .text_color(rgba_hex(fg, 1.0))
        .h(px(height))
        .on_click(cx.listener(
            move |this: &mut T, _: &ClickEvent, window: &mut Window, cx: &mut Context<T>| {
                on_main(this, window, cx);
            },
        ));

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(sx(2.0))
        .child(drop_btn)
        .child(main_btn)
        .into_any_element()
}
