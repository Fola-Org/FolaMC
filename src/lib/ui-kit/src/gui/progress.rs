//! Material 3 Expressive progress indicators, painted to the REAL spec
//! numbers.
//!
//! The tokens are pulled from the spec's own implementation — AndroidX
//! Compose Material 3's `WavyProgressIndicatorDefaults` →
//! `LinearProgressIndicatorTokens` / `CircularProgressIndicatorTokens`
//! (the numbers behind m3.material.io/components/progress-indicators):
//!
//! **Linear** — thickness 4dp (active AND track), wave amplitude 3dp,
//! wavelength 40dp determinate / 20dp indeterminate, container height
//! 4dp straight / 10dp wavy (LargeHeight), a **4dp gap**
//! (TrackActiveSpace) between the active indicator and the track, a
//! **4dp stop indicator** dot at the end of the track
//! (StopSize, StopTrailingSpace 0), and a wave speed of one wavelength
//! per second.
//!
//! **Circular** — thickness 4dp at every size, wave amplitude **1.6dp**,
//! wavelength **15dp**, the same 4dp track-active gap, sizes 40dp / 48dp
//! (LargeSize); below 40dp there is no room for track + gap + wave, so
//! compact indicators draw the straight variant on one shared radius.
//!
//! **The determinate amplitude profile** — the spec's `indicatorAmplitude`
//! lambda: the bar sits FLAT up to 10% of progress, waves at full
//! amplitude through the middle, and flattens back out at 95% (eased
//! over a 3% window here so the wave grows in instead of popping).
//!
//! Correctness notes (the numbers the first cut got wrong, caught on
//! video and fixed):
//! - the wave's spatial frequency is **arc-length in px**, not degrees;
//! - the wave phase advances at **one wavelength per second**
//!   (waveSpeed), never faster — the "travelling" feel at unchanged
//!   pacing;
//! - strokes use **round joins and round caps** — the miter default
//!   spiked every sine crest;
//! - **the track never runs under the active wave**: it starts after
//!   the 4dp gap (the full-width track straight through the wave's band
//!   read as the bar overlapping itself with blank segments — the
//!   single most visible wrong note in the old paint).

use gpui_kit::*;
use gpui_kit_material::prelude::*;

// ─── The M3 expressive tokens (dp values from the spec's implementation) ────

/// Linear: ActiveThickness = TrackThickness = 4dp.
const LINEAR_THICKNESS: f32 = 4.0;
/// Linear: ActiveWaveAmplitude = 3dp.
const WAVE_AMPLITUDE: f32 = 3.0;
/// Linear: ActiveWaveWavelength = 40dp (the determinate wave).
const WAVE_LENGTH: f32 = 40.0;
/// Linear: IndeterminateActiveWaveWavelength = 20dp.
const WAVE_LENGTH_INDETERMINATE: f32 = 20.0;
/// Linear: Height = 4dp (the straight variant's container).
const LINEAR_HEIGHT: f32 = 4.0;
/// Linear: LargeHeight = 10dp (the wavy variant's container).
const LINEAR_LARGE_HEIGHT: f32 = 10.0;
/// Linear: TrackActiveSpace = 4dp — the gap between the active
/// indicator and the track.
const TRACK_ACTIVE_GAP: f32 = 4.0;
/// Linear: StopSize = 4dp — the stop indicator dot at the track's end.
const STOP_SIZE: f32 = 4.0;
/// Circular: ActiveWaveAmplitude = 1.6dp.
const CIRC_WAVE_AMPLITUDE: f32 = 1.6;
/// Circular: ActiveWaveWavelength = 15dp.
const CIRC_WAVE_LENGTH: f32 = 15.0;

/// waveSpeed: the default equals the wavelength — one full wave per
/// second. The phase is kept inside one turn so long-running clocks do
/// not lose precision.
fn wave_phase(now_ms: f64) -> f32 {
    (((now_ms % 1000.0) / 1000.0) * std::f64::consts::TAU) as f32
}

/// The wave's vertical offset at `x` — a sine of period exactly
/// `lambda`, phase-shifted by `phase` radians.
fn wave_y(x: f32, lambda: f32, phase: f32) -> f32 {
    ((x / lambda) * std::f32::consts::TAU + phase).sin()
}

/// The determinate amplitude profile — the spec's `indicatorAmplitude`:
/// 0 up to 10% progress, full through the middle, 0 from 95%, eased
/// over a 3% window each side so the wave grows in and out instead of
/// popping.
fn wave_amplitude_fraction(progress: f32) -> f32 {
    if progress <= 0.10 || progress >= 0.95 {
        return 0.0;
    }
    let ramp_in = ((progress - 0.10) / 0.03).clamp(0.0, 1.0);
    let ramp_out = ((0.95 - progress) / 0.03).clamp(0.0, 1.0);
    ramp_in.min(ramp_out)
}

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

/// The spec sizes: stroke 4dp at 40/44/48 (and the 52 the installer
/// asks for); compact sizes below 40 keep the kit's size/10 stroke so a
/// 22dp step-row indicator stays readable.
fn spec_stroke(size: f32) -> f32 {
    if size >= 40.0 {
        LINEAR_THICKNESS
    } else {
        (size * 0.1).max(2.5)
    }
}

// ─── Circular ───────────────────────────────────────────────────────────────

/// The circular M3E indicator: a stroked track ring plus the active arc.
///
/// `fraction`:
/// - `None` — indeterminate: a ~270° arc rotating one calm lap per
///   1400ms;
/// - `Some(f)` — determinate: the sweep grows with the fraction from
///   12 o'clock.
///
/// `wavy` selects the M3E wavy variant — honoured only at the spec's
/// wavy size (≥48dp, the LargeSize pair); smaller rings fall back to
/// the straight arc because track + 4dp gap + wave does not fit.
pub fn m3e_circular_indicator(
    size: f32,
    now_ms: f64,
    fraction: Option<f32>,
    wavy: bool,
) -> AnyElement {
    let stroke = spec_stroke(size);
    let track_stroke = if size >= 40.0 { LINEAR_THICKNESS } else { stroke * 0.8 };
    // Indeterminate: the MUI "circular with track" look — a ~270° arc
    // with round caps riding the visible track, one calm lap per
    // 1400ms. Determinate: the arc is value × 360°, parked at 12
    // o'clock on the same track (no rotation), so the ring reads as a
    // real progress gauge.
    let (rotation_deg, sweep_deg) = match fraction {
        None => ((((now_ms % 1400.0) / 1400.0) * 360.0) as f32, 270.0_f32),
        Some(f) => (-90.0, (360.0 * f.clamp(0.0, 1.0)).max(2.0)),
    };
    // The wave is a LargeSize feature (48dp on the spec sheet).
    let wavy = wavy && size >= 48.0;
    // A gentle amplitude breath (±18%) keeps the indeterminate wave
    // alive without adding speed.
    let breath = if wavy && fraction.is_none() {
        1.0 + 0.18 * (((now_ms % 2100.0) / 2100.0) * std::f64::consts::TAU).sin() as f32
    } else {
        1.0
    };
    let amplitude = if wavy { CIRC_WAVE_AMPLITUDE * breath } else { 0.0 };
    // The wave crawls along the arc at one wavelength per second — the
    // M3E wavy "travelling" feel without touching the spin pace.
    let wave_drift = if wavy { wave_phase(now_ms) } else { 0.0 };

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
                    // track's inner edge by the 4dp TrackActiveSpace
                    // plus the wave's amplitude; compact sizes share
                    // ONE radius (the arc rides over its track — no
                    // gap, no wave).
                    let (r_track, r_active) = if size >= 40.0 {
                        let r_track = side / 2.0 - track_stroke / 2.0 - 1.0;
                        let r_active = r_track
                            - track_stroke / 2.0
                            - TRACK_ACTIVE_GAP
                            - stroke / 2.0
                            - amplitude.max(0.0);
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
                                // (÷λ) → radians (×TAU), plus the drift.
                                amplitude
                                    * (((deg - start).to_radians() * r_active
                                        / CIRC_WAVE_LENGTH.max(1.0)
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

// ─── Linear ─────────────────────────────────────────────────────────────────

/// The M3E linear indicator (the launcher's Progressbar):
///
/// - **determinate** paints the spec's composition: the ACTIVE
///   indicator (straight below 10% progress, waving through the middle,
///   straight again from 95% — the amplitude profile above), then the
///   **4dp gap**, then the TRACK, then the **4dp stop-indicator dot** at
///   the end. The track never runs under the active wave.
/// - **indeterminate** (`fraction <= 0.02`) is a traveller on a
///   full-width track: the wavy variant rides a wave segment
///   (20dp wavelength, full amplitude) that sweeps across with the
///   MUI pacing; the flat variant keeps MUI's two-keyframe Linear
///   indeterminate. Both carry the stop-indicator dot.
///
/// The container height is 10dp in wavy mode (LargeHeight) and 4dp flat
/// — the flat fill inside a wavy-capable bar centres in the 10dp box so
/// the layout does not jump when the wave eases in.
pub fn m3e_linear_indicator(now_ms: f64, fraction: f32, wavy: bool) -> AnyElement {
    let f = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if f <= 0.02 {
        if wavy {
            linear_indeterminate_wavy(now_ms)
        } else {
            linear_indeterminate_flat(now_ms)
        }
    } else {
        linear_determinate(now_ms, f, wavy)
    }
}

/// The determinate paint: active indicator + gap + track + stop dot.
fn linear_determinate(now_ms: f64, f: f32, wavy: bool) -> AnyElement {
    let height = if wavy { LINEAR_LARGE_HEIGHT } else { LINEAR_HEIGHT };
    let mid = height / 2.0;
    let amp = if wavy {
        WAVE_AMPLITUDE * wave_amplitude_fraction(f)
    } else {
        0.0
    };
    let phase = wave_phase(now_ms);
    div()
        .relative()
        .w_full()
        .h(px(height))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    if w <= 2.0 {
                        return;
                    }
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let fill = (w * f).min(w);

                    // 1. The ACTIVE indicator: 0 → fill, straight or
                    //    waving with the spec's 40dp wavelength.
                    let steps = ((fill / 2.0).ceil() as usize).max(8);
                    let mut active = stroked(LINEAR_THICKNESS);
                    for i in 0..=steps {
                        let x = fill * i as f32 / steps as f32;
                        let y = mid + amp * wave_y(x, WAVE_LENGTH, phase);
                        let p = point(px(ox + x), px(oy + y));
                        if i == 0 {
                            active.move_to(p);
                        } else {
                            active.line_to(p);
                        }
                    }
                    if let Ok(path) = active.build() {
                        window.paint_path(path, color(ColorRole::PRIMARY));
                    }

                    // 2. The TRACK: after the 4dp gap, ending where the
                    //    stop indicator takes over. Never under the fill.
                    let track_x0 = fill + TRACK_ACTIVE_GAP;
                    let track_x1 = w - STOP_SIZE;
                    if track_x1 > track_x0 + 1.0 {
                        let mut track = stroked(LINEAR_THICKNESS);
                        track.move_to(point(px(ox + track_x0), px(oy + mid)));
                        track.line_to(point(px(ox + track_x1), px(oy + mid)));
                        if let Ok(path) = track.build() {
                            window.paint_path(path, color(ColorRole::SECONDARY_CONTAINER));
                        }
                    }

                    // 3. The STOP indicator: the 4dp dot at the very end.
                    paint_stop_dot(window, ox + w - STOP_SIZE / 2.0, oy + mid);
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .into_any_element()
}

/// The flat indeterminate paint: MUI's Linear indeterminate — two bars
/// easing along a full-width track — plus the stop-indicator dot.
///
/// Each bar slides its edges from (left0, right0) to (left1, right1)
/// during the first 60% of a 2.1s cycle and holds; the second bar is
/// offset by 1150ms. Edges are percentages of the track, clipped to the
/// canvas.
fn linear_indeterminate_flat(now_ms: f64) -> AnyElement {
    div()
        .relative()
        .w_full()
        .h(px(LINEAR_HEIGHT))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    if w <= 2.0 {
                        return;
                    }
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let mid = LINEAR_HEIGHT / 2.0;

                    // The full-width track.
                    let mut track = stroked(LINEAR_THICKNESS);
                    track.move_to(point(px(ox), px(oy + mid)));
                    track.line_to(point(px(ox + w - STOP_SIZE), px(oy + mid)));
                    if let Ok(path) = track.build() {
                        window.paint_path(path, color(ColorRole::SECONDARY_CONTAINER));
                    }

                    // The two travelling bars (MUI's keyframes).
                    let mut bar = |edges: (f32, f32, f32, f32), delay: f64| {
                        let (l0, r0, l1, r1) = edges;
                        let t = cycle_t(now_ms, delay);
                        let left = mui_edge(t, l0, l1);
                        let right = mui_edge(t, r0, r1);
                        let x0 = (w * left / 100.0).clamp(0.0, w);
                        let x1 = (w * right / 100.0).clamp(0.0, w);
                        if x1 - x0 < 0.5 {
                            return;
                        }
                        let mut path = stroked(LINEAR_THICKNESS);
                        path.move_to(point(px(ox + x0), px(oy + mid)));
                        path.line_to(point(px(ox + x1), px(oy + mid)));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color(ColorRole::PRIMARY));
                        }
                    };
                    bar((0.0, -35.0, 100.0, -90.0), 0.0);
                    bar((-200.0, 100.0, 107.0, -8.0), 1150.0);

                    paint_stop_dot(window, ox + w - STOP_SIZE / 2.0, oy + mid);
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .into_any_element()
}

/// The wavy indeterminate paint: a wave segment (the spec's 20dp
/// indeterminate wavelength, full 3dp amplitude) travelling across the
/// full-width track with the MUI pacing — one wavelength per second of
/// phase on top of the sweep, so the crest visibly rolls forward.
fn linear_indeterminate_wavy(now_ms: f64) -> AnyElement {
    div()
        .relative()
        .w_full()
        .h(px(LINEAR_LARGE_HEIGHT))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    if w <= 2.0 {
                        return;
                    }
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let mid = LINEAR_LARGE_HEIGHT / 2.0;
                    let phase = wave_phase(now_ms);

                    // The full-width track under the traveller.
                    let mut track = stroked(LINEAR_THICKNESS);
                    track.move_to(point(px(ox), px(oy + mid)));
                    track.line_to(point(px(ox + w - STOP_SIZE), px(oy + mid)));
                    if let Ok(path) = track.build() {
                        window.paint_path(path, color(ColorRole::SECONDARY_CONTAINER));
                    }

                    // The travelling wave segment: edges per MUI's
                    // primary keyframes (percent of width), sampled as a
                    // sine anchored to the segment's own left edge.
                    let t = cycle_t(now_ms, 0.0);
                    let left = mui_edge(t, -35.0, 100.0);
                    let right = mui_edge(t, 100.0, -90.0);
                    let x0 = (w * left / 100.0).clamp(0.0, w);
                    let x1 = (w * right / 100.0).clamp(0.0, w);
                    let vis = x1 - x0;
                    if vis > 1.0 {
                        let mut wave = stroked(LINEAR_THICKNESS);
                        let steps = ((vis / 2.0).ceil() as usize).max(8);
                        for i in 0..=steps {
                            let local_x = vis * i as f32 / steps as f32;
                            let y = mid + WAVE_AMPLITUDE
                                * wave_y(local_x, WAVE_LENGTH_INDETERMINATE, phase);
                            let p = point(px(ox + x0 + local_x), px(oy + y));
                            if i == 0 {
                                wave.move_to(p);
                            } else {
                                wave.line_to(p);
                            }
                        }
                        if let Ok(path) = wave.build() {
                            window.paint_path(path, color(ColorRole::PRIMARY));
                        }
                    }

                    paint_stop_dot(window, ox + w - STOP_SIZE / 2.0, oy + mid);
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .into_any_element()
}

// ─── Shared paint helpers ───────────────────────────────────────────────────

/// The 4dp stop-indicator dot — a filled circle at (x, y), in the
/// active colour per the spec (StopColor = primary).
fn paint_stop_dot(window: &mut Window, x: f32, y: f32) {
    let radius = STOP_SIZE / 2.0;
    let mut dot = PathBuilder::default().with_style(PathStyle::Fill(Default::default()));
    let sides = 24;
    let mut points = Vec::with_capacity(sides);
    for i in 0..sides {
        let a = (i as f32 / sides as f32) * std::f32::consts::TAU;
        points.push(point(px(x + radius * a.cos()), px(y + radius * a.sin())));
    }
    dot.add_polygon(&points, true);
    if let Ok(path) = dot.build() {
        window.paint_path(path, color(ColorRole::PRIMARY));
    }
}

/// MUI's cycle clock: `t` in 0..1 of a 2100ms cycle, delayed per bar.
fn cycle_t(now_ms: f64, delay_ms: f64) -> f32 {
    const CYCLE_MS: f64 = 2100.0;
    ((((now_ms + delay_ms) % CYCLE_MS) / CYCLE_MS) as f32)
}

/// One MUI indeterminate edge: the keyframes run during the first 60%
/// of the cycle (CSS ease-in-out) and hold the end state.
fn mui_edge(t: f32, from: f32, to: f32) -> f32 {
    let t = if t >= 0.6 { 1.0 } else { t / 0.6 };
    from + (to - from) * ease_in_out(t)
}

/// CSS `ease-in-out`.
fn ease_in_out(t: f32) -> f32 {
    if t < 0.5 {
        2.0 * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
    }
}

#[cfg(test)]
mod tests {
    // NOTE: no `use super::*` — this module's own `use gpui_kit::*` glob
    // rides along with it, and with test-support that glob carries
    // GPUI's `test` macro, which shadows the built-in #[test] and
    // recurses the compiler into a SIGSEGV (the kit's lib.rs note and
    // version.rs document the same trap). Import explicitly.
    use super::{cycle_t, mui_edge, wave_amplitude_fraction, wave_phase, wave_y};

    #[test]
    fn amplitude_follows_the_spec_profile() {
        // Flat up to 10% — the spec's "sets the amplitude to the max on
        // 10%": nothing before it.
        assert_eq!(wave_amplitude_fraction(0.0), 0.0);
        assert_eq!(wave_amplitude_fraction(0.05), 0.0);
        assert_eq!(wave_amplitude_fraction(0.10), 0.0);
        // Full through the middle.
        assert_eq!(wave_amplitude_fraction(0.5), 1.0);
        assert_eq!(wave_amplitude_fraction(0.80), 1.0);
        // Flat again from 95% — the bar straightens out into the stop
        // dot instead of crashing into it waving.
        assert_eq!(wave_amplitude_fraction(0.95), 0.0);
        assert_eq!(wave_amplitude_fraction(1.0), 0.0);
        // The 3% ease windows — strictly between 0 and 1.
        assert!((0.0..1.0).contains(&wave_amplitude_fraction(0.11)));
        assert!((0.0..1.0).contains(&wave_amplitude_fraction(0.94)));
    }

    #[test]
    fn the_wave_repeats_exactly_one_wavelength() {
        // A sine of period exactly lambda: zero crossings on the
        // wavelength, the first quarter up, the third down.
        assert!(wave_y(0.0, 40.0, 0.0).abs() < 1e-6);
        assert!(wave_y(40.0, 40.0, 0.0).abs() < 1e-6);
        assert!(wave_y(80.0, 40.0, 0.0).abs() < 1e-6);
        assert!(wave_y(10.0, 40.0, 0.0) > 0.99);
        assert!(wave_y(30.0, 40.0, 0.0) < -0.99);
    }

    #[test]
    fn mui_edges_ease_then_hold() {
        // The keyframes run during the first 60% of the cycle and hold
        // the end state — MUI's Linear indeterminate timing.
        assert_eq!(mui_edge(0.0, -35.0, 100.0), -35.0);
        assert_eq!(mui_edge(0.3, -35.0, 100.0), -35.0 + 135.0 * 0.5);
        assert_eq!(mui_edge(0.6, -35.0, 100.0), 100.0);
        assert_eq!(mui_edge(1.0, -35.0, 100.0), 100.0);
        // The second bar's edges ride the same curve, delayed only.
        assert_eq!(mui_edge(0.0, -200.0, 107.0), -200.0);
        assert_eq!(mui_edge(0.6, -200.0, 107.0), 107.0);
    }

    #[test]
    fn the_cycle_clock_stays_inside_one_turn() {
        assert_eq!(cycle_t(0.0, 0.0), 0.0);
        assert_eq!(cycle_t(2100.0, 0.0), 0.0);
        assert!((cycle_t(1050.0, 0.0) - 0.5).abs() < 1e-6);
        assert!((cycle_t(0.0, 1150.0) - (1150.0 / 2100.0) as f32).abs() < 1e-6);
    }

    #[test]
    fn the_wave_phase_advances_one_wavelength_per_second() {
        // waveSpeed == wavelength: one full turn per second.
        assert!(wave_phase(0.0).abs() < 1e-6);
        assert!(wave_phase(250.0) - (std::f32::consts::FRAC_PI_2) < 1e-5);
        assert!(wave_phase(1000.0).abs() < 1e-5);
        assert!(wave_phase(124000.0).abs() < 1e-5); // long-running clocks hold precision
    }
}
