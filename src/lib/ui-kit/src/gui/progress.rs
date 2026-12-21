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
    // One calm lap per 1400ms.
    let rotation_deg = (((now_ms % 1400.0) / 1400.0) * 360.0) as f32;
    // Sweep: 90° at rest, 330° at full — the arc visibly fills.
    let sweep_deg = match fraction {
        None => 90.0_f32,
        Some(f) => 90.0 + 240.0 * f.clamp(0.0, 1.0),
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

/// Butt-capped stroked-path builder (the comet's segments butt-join so
/// the per-segment alpha fade doesn't double-darken at the joints).
fn stroked_butt(width: f32) -> PathBuilder {
    PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Butt,
        line_join: LineJoin::Round,
        ..Default::default()
    }))
}

/// The Gemini-web loading spinner (user's video 4): a single open blue
/// arc (~280° indeterminate), bright head fading into a comet tail,
/// rotating clockwise one lap per second — no track ring, no center dot.
///
/// `fraction` (determinate) grows the sweep from 90° to 330° like the M3
/// indicator, still wearing the comet fade; `None`/indeterminate runs the
/// full 280° comet. The tail is painted as ~28 butt-joined segments whose
/// alpha decays head→tail, which reads exactly like the gradient fade in
/// the reference at these sizes (a linear gradient across the bounding
/// box would not follow the arc).
pub fn gemini_spinner(size: f32, now_ms: f64, fraction: Option<f32>) -> AnyElement {
    const HEAD: u32 = 0x4285F4; // Google blue, straight from the video.
    let stroke = (size * 0.115).max(2.0);
    // One lap per second, clockwise.
    let rotation_deg = (((now_ms % 1000.0) / 1000.0) * 360.0) as f32;
    let sweep_deg = match fraction {
        None => 280.0_f32,
        Some(f) => 90.0 + 240.0 * f.clamp(0.0, 1.0),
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
                    let r = side / 2.0 - stroke / 2.0 - 1.0;

                    let arc_point = |deg: f32| {
                        let a = deg.to_radians();
                        point(px(cx_f + r * a.cos()), px(cy_f + r * a.sin()))
                    };

                    // Paint tail→head so the bright end is the last (and
                    // overlaps nothing — segments butt-join exactly).
                    let segments = 28usize;
                    for i in 0..segments {
                        let t_head = i as f32 / (segments - 1) as f32; // 0 = tail
                        // Comet fade: bright head → pale tail (video).
                        let alpha = 0.18 + 0.82 * t_head * t_head;
                        let a0 = rotation_deg + sweep_deg * i as f32 / segments as f32;
                        let a1 = rotation_deg
                            + sweep_deg * (i + 1) as f32 / segments as f32;
                        let mut seg = stroked_butt(stroke);
                        seg.move_to(arc_point(a0));
                        seg.line_to(arc_point(a1));
                        if let Ok(path) = seg.build() {
                            window.paint_path(
                                path,
                                rgba((HEAD << 8) | (255.0 * alpha) as u32),
                            );
                        }
                    }

                    // Round caps on the two ends only.
                    for (deg, alpha) in [
                        (rotation_deg, 0.18_f32),
                        (rotation_deg + sweep_deg, 1.0_f32),
                    ] {
                        let a = deg.to_radians();
                        // A hair of length so the round caps render as a
                        // dot (zero-length strokes tessellate to nothing).
                        let hair = 0.4_f32;
                        let mut styled = PathBuilder::default().with_style(
                            PathStyle::Stroke(StrokeOptions {
                                line_width: stroke,
                                line_cap: LineCap::Round,
                                ..Default::default()
                            }),
                        );
                        styled.move_to(point(
                            px(cx_f + (r - hair) * a.cos()),
                            px(cy_f + (r - hair) * a.sin()),
                        ));
                        styled.line_to(point(
                            px(cx_f + (r + hair) * a.cos()),
                            px(cy_f + (r + hair) * a.sin()),
                        ));
                        if let Ok(path) = styled.build() {
                            window.paint_path(
                                path,
                                rgba((HEAD << 8) | (255.0 * alpha) as u32),
                            );
                        }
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
