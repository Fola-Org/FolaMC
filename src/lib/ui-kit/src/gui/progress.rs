//! Material 3 Expressive progress indicators, painted to the spec.
//!
//! The reference sheet (design example images) pins the numbers:
//! - Circular indicator sizes **40 / 44 / 48 / 52dp** with active stroke
//!   **4dp** on the small sizes and **8dp** on 52;
//! - a **1.6dp gap** between the active indicator and the track;
//! - the **wavy** variants oscillate with amplitude = **15% of the
//!   wavelength**, the wave travelling with the arc as it rotates;
//! - the track is always visible behind the active indicator
//!   (`secondaryContainer`), the active arc wears `primary`;
//! - indeterminate rotation runs one calm lap per **1400ms** — the M3
//!   cadence, not a flicker-whirl.
//!
//! Linear wavy follows the same vocabulary: 4dp stroke, 3dp amplitude,
//! 40dp wavelength (≈10dp total wave height).
//!
//! Everything is a stroked `PathBuilder` (gpui supports stroke paths with
//! rounded joins) inside a `canvas`, so the wave is a real sine ring — no
//! cookie-shape stand-ins.

use gpui_kit::*;
use gpui_kit_material::prelude::*;

/// The spec sizes: stroke 4dp at 40/44/48, 8dp at 52.
fn spec_stroke(size: f32) -> f32 {
    if size >= 50.0 {
        8.0
    } else if size >= 40.0 {
        4.0
    } else {
        // Below the spec sizes (compact in-dialog use): keep the kit's
        // size/10 stroke ratio so a 22dp step-row indicator stays readable.
        (size * 0.1).max(2.5)
    }
}

/// The circular M3E indicator: a stroked track ring plus the active arc.
///
/// `fraction`:
/// - `None` — indeterminate: a 90° arc rotating one lap per 1400ms;
/// - `Some(f)` — determinate: the sweep grows from 90° to 330° with the
///   fraction, while the whole arc keeps its slow rotation.
///
/// `wavy` selects the M3E wavy variant (amplitude 15% of wavelength,
/// wavelength 36% of size — about five crests around the ring).
pub fn m3e_circular_indicator(
    size: f32,
    now_ms: f64,
    fraction: Option<f32>,
    wavy: bool,
) -> AnyElement {
    let stroke = spec_stroke(size);
    let track_stroke = if size >= 40.0 { 4.0 } else { stroke * 0.8 };
    // One calm lap per 1400ms.
    let rotation_deg = (((now_ms % 1400.0) / 1400.0) * 360.0) as f32;
    // Sweep: 90° at rest, 330° at full — the arc visibly fills.
    let sweep_deg = match fraction {
        None => 90.0_f32,
        Some(f) => 90.0 + 240.0 * f.clamp(0.0, 1.0),
    };
    // Wavy geometry (spec: amplitude 15% of wavelength, λ = 36% of size).
    let lambda = size * 0.36;
    let amplitude = if wavy { lambda * 0.15 } else { 0.0 };
    // A gentle amplitude breath (±18%) keeps the indeterminate wave alive
    // without adding speed.
    let breath = if fraction.is_none() {
        1.0 + 0.18 * (((now_ms % 2100.0) / 2100.0) * std::f64::consts::TAU).sin() as f32
    } else {
        1.0
    };
    let amplitude = amplitude * breath;

    div()
        .size(px(size))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let side = f32::from(bounds.size.width.min(bounds.size.height));
                    let cx_f = f32::from(bounds.center().x);
                    let cy_f = f32::from(bounds.center().y);
                    let r_track = side / 2.0 - track_stroke / 2.0 - 1.0;
                    // The active arc's mean radius clears the track's inner
                    // edge by the 1.6dp gap, plus room for the wave crests.
                    let r_active =
                        r_track - track_stroke / 2.0 - 1.6 - stroke / 2.0 - amplitude.max(0.0);

                    // ── The track: a full stroked circle ──────────────
                    let track_point = |deg: f32| {
                        let a = deg.to_radians();
                        point(px(cx_f + r_track * a.cos()), px(cy_f + r_track * a.sin()))
                    };
                    let mut track = PathBuilder::stroke(px(track_stroke));
                    track.move_to(track_point(0.0));
                    for i in 1..=72 {
                        track.line_to(track_point(i as f32 * 5.0));
                    }
                    track.close();
                    if let Ok(path) = track.build() {
                        window.paint_path(path, color(ColorRole::SECONDARY_CONTAINER));
                    }

                    // ── The active arc: rotating (optionally wavy) sweep ─
                    let arc_point = |deg: f32| {
                        // The wave is anchored to the arc's own angle, so
                        // the crests travel with the rotation.
                        let a = deg.to_radians();
                        let r = r_active
                            + if wavy {
                                amplitude
                                    * ((deg / lambda.max(1.0) * 2.0 * std::f32::consts::PI).sin())
                            } else {
                                0.0
                            };
                        point(px(cx_f + r * a.cos()), px(cy_f + r * a.sin()))
                    };
                    let mut active = PathBuilder::stroke(px(stroke));
                    let start = rotation_deg;
                    let steps = ((sweep_deg / 2.5).ceil() as usize).max(8);
                    active.move_to(arc_point(start));
                    for i in 1..=steps {
                        active.line_to(arc_point(start + sweep_deg * i as f32 / steps as f32));
                    }
                    if let Ok(path) = active.build() {
                        window.paint_path(path, color(ColorRole::PRIMARY));
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// The M3E linear indicator. The straight variant keeps the kit bar
/// vocabulary (4dp height); the wavy variant rides the spec numbers —
/// 4dp stroke, 3dp amplitude, 40dp wavelength (10dp total wave height) —
/// with the wave easing in as the indicator becomes active.
///
/// Both variants are width-fluid (they fill the parent).
///
/// `fraction <= 0.0` renders the indeterminate travelling wave/segment;
/// `Some(f) > 0` renders the determinate fill.
pub fn m3e_linear_indicator(now_ms: f64, fraction: f32, wavy: bool) -> AnyElement {
    let total_h = if wavy { 10.0 } else { 4.0 };

    if !wavy {
        // Straight: the classic bar — track + fill / travelling segment.
        let track = div()
            .relative()
            .w_full()
            .h(px(total_h))
            .rounded_full()
            .bg(color(ColorRole::SECONDARY_CONTAINER))
            .overflow_hidden();
        if fraction <= 0.02 {
            let phase = ((now_ms % 1100.0) / 1100.0) as f32;
            let x = -30.0 + 130.0 * phase;
            return track
                .child(
                    div()
                        .absolute()
                        .left(relative(x / 100.0))
                        .w(relative(0.30))
                        .h_full()
                        .rounded_full()
                        .bg(color(ColorRole::PRIMARY)),
                )
                .into_any_element();
        }
        return track
            .child(
                div()
                    .h_full()
                    .w(relative(fraction.clamp(0.0, 1.0)))
                    .rounded_full()
                    .bg(color(ColorRole::PRIMARY)),
            )
            .into_any_element();
    }

    // Wavy: a stroked sine strip on a straight track. The strip is
    // width-fluid — the wave is drawn across the element's own bounds.
    let mid_y = total_h / 2.0;
    // Fraction / travel are resolved inside the paint closure, where the
    // real element width is known.
    let indeterminate = fraction <= 0.02;
    let frac = fraction.clamp(0.0, 1.0);
    let phase = ((now_ms % 1100.0) / 1100.0) as f32;
    let amp = if indeterminate {
        3.0 * (0.55 + 0.45 * (((now_ms % 1400.0) / 1400.0) * std::f64::consts::TAU).sin() as f32)
    } else {
        3.0
    };

    div()
        .relative()
        .w_full()
        .h(px(total_h))
        .child(
            // The straight track (secondaryContainer) under the wave.
            div()
                .absolute()
                .top(px(mid_y - 2.0))
                .w_full()
                .h(px(4.0))
                .rounded_full()
                .bg(color(ColorRole::SECONDARY_CONTAINER)),
        )
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let width = f32::from(bounds.size.width);
                    if width <= 2.0 {
                        return;
                    }
                    let (travel, clip_w) = if indeterminate {
                        // A 30% segment travelling across the track.
                        let seg = width * 0.30;
                        ((width * 1.30) * phase - seg, seg)
                    } else {
                        (0.0, width * frac)
                    };
                    let clip_w = clip_w.min(width - travel.max(0.0));
                    if clip_w <= 1.0 {
                        return;
                    }
                    let lambda = 40.0_f32;
                    let mut wave = PathBuilder::stroke(px(4.0));
                    let mut first = true;
                    let steps = ((clip_w / 2.0).ceil() as usize).max(8);
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    for i in 0..=steps {
                        let x = ox + clip_w * i as f32 / steps as f32;
                        let y = oy + mid_y + amp * ((x / lambda * std::f32::consts::TAU).sin());
                        if first {
                            wave.move_to(point(px(x), px(y)));
                            first = false;
                        } else {
                            wave.line_to(point(px(x), px(y)));
                        }
                    }
                    if let Ok(path) = wave.build() {
                        window.paint_path(path, color(ColorRole::PRIMARY));
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .into_any_element()
}
