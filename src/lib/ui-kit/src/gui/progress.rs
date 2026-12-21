//! Material 3 Expressive progress indicators, painted to the spec.
//!
//! The reference sheet (design example images) pins the numbers:
//! - Circular indicator sizes **40 / 44 / 48 / 52dp** with active stroke
//!   **4dp** on the small sizes and **8dp** on 52;
//! - a **1.6dp gap** between the active indicator and the track — marked
//!   on the sheet only for the **wavy** 48/52 pair;
//! - the **wavy** variants oscillate with amplitude = **15% of the
//!   wavelength**, the wave travelling along the arc as it rotates;
//! - the track is always visible behind the active indicator
//!   (`secondaryContainer`), the active arc wears `primary`;
//! - indeterminate rotation runs one calm lap per **1400ms** — the M3
//!   cadence, not a flicker-whirl.
//!
//! Linear wavy follows the same vocabulary: 4dp stroke, 3dp amplitude,
//! 40dp wavelength (≈10dp total wave height).
//!
//! Correctness notes (the first cut of this module had two visible bugs,
//! caught on video):
//! - the wave's spatial frequency is **arc-length in px**, not degrees —
//!   mixing the two made a 22px ring draw ~45 crests (aliased fuzz);
//! - the wave phase is anchored to the **segment**, never to absolute
//!   window x, so a travelling segment carries its wave instead of the
//!   wave crawling sideways under it;
//! - strokes use **round joins and round caps** — the miter default
//!   spiked every sine crest;
//! - below 48px there is no room for track + gap + wave clearance, so
//!   compact sizes render the straight variant on a single shared radius
//!   (the arc rides over its track), exactly like the M3 compact spec.

use gpui_kit::*;
use gpui_kit_material::prelude::*;

/// A stroked-path builder with the M3E caps/joins: round ends, round
/// corners — no miter spikes on wave crests, rounded arc ends per spec.
fn stroked(width: f32) -> PathBuilder {
    PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }))
}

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
/// `wavy` selects the M3E wavy variant — honoured only at the spec wavy
/// sizes (≥48dp, the sheet's 48/52 pair); smaller sizes fall back to the
/// straight arc because track + gap + wave clearance does not fit.
pub fn m3e_circular_indicator(
    size: f32,
    now_ms: f64,
    fraction: Option<f32>,
    wavy: bool,
) -> AnyElement {
    let stroke = spec_stroke(size);
    let track_stroke = if size >= 40.0 { 4.0 } else { stroke * 0.8 };
    // Indeterminate: the MUI "circular with track" look from the user's
    // reference — a ~270° arc with round caps riding the visible track,
    // one calm lap per 1400ms. Determinate: the arc is value × 360°,
    // parked at 12 o'clock on the same track (no rotation), so the ring
    // reads as a real progress gauge.
    let (rotation_deg, sweep_deg) = match fraction {
        None => ((((now_ms % 1400.0) / 1400.0) * 360.0) as f32, 270.0_f32),
        Some(f) => (-90.0, (360.0 * f.clamp(0.0, 1.0)).max(2.0)),
    };
    // The sheet marks wavy + gap only on the 48/52 pair.
    let wavy = wavy && size >= 48.0;
    // Wavy geometry (spec: amplitude 15% of wavelength, λ = 36% of size).
    let lambda = size * 0.36;
    // A gentle amplitude breath (±18%) keeps the indeterminate wave alive
    // without adding speed.
    let breath = if wavy && fraction.is_none() {
        1.0 + 0.18 * (((now_ms % 2100.0) / 2100.0) * std::f64::consts::TAU).sin() as f32
    } else {
        1.0
    };
    let amplitude = if wavy { lambda * 0.15 * breath } else { 0.0 };
    // The wave crawls slowly along the arc (one wavelength per 1.6s) —
    // the M3E wavy "travelling" feel without touching the spin pace.
    let wave_drift = if wavy {
        (((now_ms % 1600.0) / 1600.0) * std::f64::consts::TAU) as f32
    } else {
        0.0
    };

    div()
        .size(px(size))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let side = f32::from(bounds.size.width.min(bounds.size.height));
                    let cx_f = f32::from(bounds.center().x);
                    let cy_f = f32::from(bounds.center().y);

                    // Radii. At spec sizes the active arc clears the
                    // track's inner edge by the 1.6dp gap plus wave
                    // crests; compact sizes share ONE radius (the arc
                    // rides over the track — no gap, no wave).
                    let (r_track, r_active) = if size >= 40.0 {
                        let r_track = side / 2.0 - track_stroke / 2.0 - 1.0;
                        let r_active =
                            r_track - track_stroke / 2.0 - 1.6 - stroke / 2.0 - amplitude.max(0.0);
                        (r_track, r_active)
                    } else {
                        let r = side / 2.0 - stroke.max(track_stroke) / 2.0 - 1.0;
                        (r, r)
                    };

                    // ── The track: a full stroked circle ──────────────
                    let track_point = |deg: f32| {
                        let a = deg.to_radians();
                        point(px(cx_f + r_track * a.cos()), px(cy_f + r_track * a.sin()))
                    };
                    let mut track = stroked(track_stroke);
                    track.move_to(track_point(0.0));
                    for i in 1..=72 {
                        track.line_to(track_point(i as f32 * 5.0));
                    }
                    track.close();
                    if let Ok(path) = track.build() {
                        window.paint_path(path, color(ColorRole::SECONDARY_CONTAINER));
                    }

                    // ── The active arc: rotating (optionally wavy) sweep ─
                    // The wave phase is anchored to the arc's start in
                    // ARC-LENGTH PIXELS (deg → px via r·θ): the crest
                    // count around the ring stays fixed at
                    // circumference/λ regardless of size, and the drift
                    // slides the crests along the arc slowly.
                    let arc_point = move |start: f32, deg: f32| {
                        let a = deg.to_radians();
                        let r = r_active
                            + if wavy {
                                // Phase in radians: arc-length px → cycles
                                // (÷λ) → radians (×TAU), plus the slow drift.
                                amplitude
                                    * (((deg - start).to_radians() * r_active / lambda.max(1.0)
                                        * std::f32::consts::TAU
                                        + wave_drift)
                                        .sin())
                            } else {
                                0.0
                            };
                        point(px(cx_f + r * a.cos()), px(cy_f + r * a.sin()))
                    };
                    let mut active = stroked(stroke);
                    let start = rotation_deg;
                    // Sample finely enough to resolve the wave (≈0.75px
                    // per step); coarse for the straight arc.
                    let step_deg = if wavy { 1.5 } else { 3.0 };
                    let steps = ((sweep_deg / step_deg).ceil() as usize).max(8);
                    active.move_to(arc_point(start, start));
                    for i in 1..=steps {
                        active.line_to(arc_point(
                            start,
                            start + sweep_deg * i as f32 / steps as f32,
                        ));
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

/// The M3E linear indicator (design review, video 1: "the download jar
/// bar runs like that — make it flat from start, then from 10% make it
/// wavy with animations"):
///
/// - **indeterminate** (`fraction <= 0.02`, a "run bar") renders the FLAT
///   straight variant — a travelling segment, never a crawling wave;
/// - a **determinate fill stays flat below 10%** progress;
/// - from **10% the wave eases in** — its amplitude ramps 0→full between
///   10% and 20% on the slow drift, so the wave visibly "starts".
///
/// The straight variant keeps the kit bar vocabulary (4dp height); the
/// wavy variant rides the spec numbers — 4dp stroke, 3dp amplitude, 40dp
/// wavelength (10dp total wave height). Both are width-fluid.
pub fn m3e_linear_indicator(now_ms: f64, fraction: f32, wavy: bool) -> AnyElement {
    let f = fraction.clamp(0.0, 1.0);
    // The wave "starts" at 5%: amplitude ramps 0→1 across 5%→15%
    // (user spec: earlier than the old 10%→20% ramp).
    let wave_ramp = ((f - 0.05) / 0.10).clamp(0.0, 1.0);
    if !wavy || f <= 0.02 || wave_ramp <= 0.0 {
        linear_flat(now_ms, f)
    } else {
        linear_wavy(now_ms, f, 3.0 * wave_ramp)
    }
}

/// The flat variant: the track with a travelling segment (indeterminate)
/// or the eased determinate fill.
fn linear_flat(now_ms: f64, fraction: f32) -> AnyElement {
    let track = div()
        .relative()
        .w_full()
        .h(px(4.0))
        .rounded_full()
        .bg(color(ColorRole::SECONDARY_CONTAINER))
        .overflow_hidden();
    if fraction <= 0.02 {
        return track
            .child(mui_indeterminate_bar(now_ms, 0.0, -35.0, 100.0, 100.0, -90.0))
            .child(mui_indeterminate_bar(now_ms, 1150.0, -200.0, 100.0, 107.0, -8.0))
            .into_any_element();
    }
    track
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0.0, 1.0)))
                .rounded_full()
                .bg(color(ColorRole::PRIMARY)),
        )
        .into_any_element()
}

/// One bar of MUI's Linear indeterminate: a 2.1s ease-in-out cycle that
/// slides the bar's edges from (left0, right0) to (left1, right1) during
/// the first 60% of the cycle and holds, offset by `delay_ms` for the
/// second bar. Edges are percentages of the track (negative = past the
/// end, clipped); the bar is whatever lies between them, as in MUI's
/// keyframes.
fn mui_indeterminate_bar(
    now_ms: f64,
    delay_ms: f64,
    left0: f32,
    right0: f32,
    left1: f32,
    right1: f32,
) -> Div {
    const CYCLE_MS: f64 = 2100.0;
    let t = (((now_ms + delay_ms) % CYCLE_MS) / CYCLE_MS) as f32;
    let t = if t >= 0.6 { 1.0 } else { t / 0.6 };
    // CSS ease-in-out.
    let e = if t < 0.5 {
        2.0 * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
    };
    div()
        .absolute()
        .left(relative((left0 + (left1 - left0) * e) / 100.0))
        .right(relative((right0 + (right1 - right0) * e) / 100.0))
        .h_full()
        .bg(color(ColorRole::PRIMARY))
}

/// The wavy variant: a stroked sine strip on a straight track, amplitude
/// `amp` (3dp full). The wave crawls slowly along the strip (one
/// wavelength per 1.6s) — the M3E travelling-crest feel at unchanged
/// pacing. The phase is anchored to the fill's left edge, so the wave
/// rides with the fill instead of sliding under it.
fn linear_wavy(now_ms: f64, fraction: f32, amp: f32) -> AnyElement {
    let total_h = 10.0;
    let mid_y = total_h / 2.0;
    let frac = fraction.clamp(0.0, 1.0);
    // The wave crawls slowly along the strip (one wavelength per 1.6s).
    let wave_drift = (((now_ms % 1600.0) / 1600.0) * std::f64::consts::TAU) as f32;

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
                    // The fill's visible span, clipped to the track.
                    let x0 = 0.0;
                    let x1 = (width * frac).min(width);
                    let vis = x1 - x0;
                    if vis <= 1.0 {
                        return;
                    }
                    let lambda = 40.0_f32;
                    let drift_cycles = wave_drift / std::f32::consts::TAU;
                    let mut wave = stroked(4.0);
                    let mut first = true;
                    let steps = ((vis / 2.0).ceil() as usize).max(8);
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    for i in 0..=steps {
                        let x_abs = x0 + vis * i as f32 / steps as f32;
                        // local_x: distance from the fill's left edge —
                        // the wave is fixed to the fill and only the
                        // slow drift moves it.
                        let local_x = x_abs;
                        let y = oy
                            + mid_y
                            + amp
                                * ((local_x / lambda + drift_cycles) * std::f32::consts::TAU).sin();
                        if first {
                            wave.move_to(point(px(ox + x_abs), px(y)));
                            first = false;
                        } else {
                            wave.line_to(point(px(ox + x_abs), px(y)));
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
