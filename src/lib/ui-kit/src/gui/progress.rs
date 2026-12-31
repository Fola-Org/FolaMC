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
//!
//! Every length here is a design pixel drawn in the UI's scale
//! (`crate::scale`), so the indicators shrink with a compact launcher; the
//! ratios — the wave's phase and pacing, the amplitude profile, the arc's
//! sweep — stay exactly as the spec has them.

use gpui_kit::*;
use gpui_kit_material::prelude::*;

// ─── The M3 expressive tokens (dp values from the spec's implementation) ────

/// Linear: ActiveThickness = TrackThickness = 4dp.
const LINEAR_THICKNESS: f32 = 4.0;
/// Linear: ActiveWaveAmplitude = 3dp.
const WAVE_AMPLITUDE: f32 = 3.0;
/// Linear: ActiveWaveWavelength = 40dp (the determinate wave).
const WAVE_LENGTH: f32 = 40.0;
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
///
/// `size` is design pixels: the ring and every length it is drawn with
/// follow the UI's scale.
pub fn m3e_circular_indicator(
    size: f32,
    now_ms: f64,
    fraction: Option<f32>,
    wavy: bool,
) -> AnyElement {
    let scale = crate::scale::ui_scale();
    let stroke = spec_stroke(size) * scale;
    let track_stroke = if size >= 40.0 {
        LINEAR_THICKNESS * scale
    } else {
        stroke * 0.8
    };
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
    let amplitude = if wavy {
        CIRC_WAVE_AMPLITUDE * breath * scale
    } else {
        0.0
    };
    // The track-active gap and the wave's wavelength, in the UI's scale.
    let gap = TRACK_ACTIVE_GAP * scale;
    let wave_length = (CIRC_WAVE_LENGTH * scale).max(1.0);
    // The wave crawls along the arc at one wavelength per second — the
    // M3E wavy "travelling" feel without touching the spin pace.
    let wave_drift = if wavy { wave_phase(now_ms) } else { 0.0 };

    div()
        .size(crate::scale::sx(size))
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
                        let r_active =
                            r_track - track_stroke / 2.0 - gap - stroke / 2.0 - amplitude.max(0.0);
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
                                    * (((deg - start).to_radians() * r_active / wave_length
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

/// The launcher's linear indicator (the Progressbar).
///
/// - **determinate** paints the M3 composition: the ACTIVE indicator (a
///   straight line, or the spec's wave when `wavy` is set), then the
///   **4dp gap**, then the TRACK, then the **4dp stop-indicator dot** at
///   the end. The track never runs under the active indicator.
/// - **indeterminate** (`fraction <= 0.02`) is the **Material 2 running
///   line** — two straight segments easing along the full-width track in
///   opposite directions on M2's 2.1 s / 1.15 s pacing — in M3 clothes
///   (rounded 4dp line, M3 track, stop-indicator dot). See
///   [`linear_indeterminate_flat`]. The `wavy` flag does not apply here:
///   the waiting bar is always the running line.
///
/// The container height is 10dp when `wavy` is set (the determinate
/// wave's LargeHeight) and 4dp flat.
pub fn m3e_linear_indicator(now_ms: f64, fraction: f32, wavy: bool) -> AnyElement {
    let f = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if f <= 0.02 {
        linear_indeterminate_flat(now_ms)
    } else {
        linear_determinate(now_ms, f, wavy)
    }
}

/// The determinate paint: active indicator + gap + track + stop dot.
fn linear_determinate(now_ms: f64, f: f32, wavy: bool) -> AnyElement {
    // The design lengths, each drawn in the UI's scale: the container, the
    // stroke, the gap, the stop dot, the wave's amplitude and wavelength.
    let scale = crate::scale::ui_scale();
    let design_height = if wavy {
        LINEAR_LARGE_HEIGHT
    } else {
        LINEAR_HEIGHT
    };
    let mid = design_height * scale / 2.0;
    let stroke = LINEAR_THICKNESS * scale;
    let gap = TRACK_ACTIVE_GAP * scale;
    let stop = STOP_SIZE * scale;
    let wave_length = WAVE_LENGTH * scale;
    let amp = if wavy {
        WAVE_AMPLITUDE * scale * wave_amplitude_fraction(f)
    } else {
        0.0
    };
    let phase = wave_phase(now_ms);
    div()
        .relative()
        .w_full()
        .h(crate::scale::sx(design_height))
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
                    let mut active = stroked(stroke);
                    for i in 0..=steps {
                        let x = fill * i as f32 / steps as f32;
                        let y = mid + amp * wave_y(x, wave_length, phase);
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
                    let track_x0 = fill + gap;
                    let track_x1 = w - stop;
                    if track_x1 > track_x0 + 1.0 {
                        let mut track = stroked(stroke);
                        track.move_to(point(px(ox + track_x0), px(oy + mid)));
                        track.line_to(point(px(ox + track_x1), px(oy + mid)));
                        if let Ok(path) = track.build() {
                            window.paint_path(path, color(ColorRole::SECONDARY_CONTAINER));
                        }
                    }

                    // 3. The STOP indicator: the 4dp dot at the very end.
                    paint_stop_dot(window, ox + w - stop / 2.0, oy + mid);
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .into_any_element()
}

/// The indeterminate paint: the Material 2 **running line** — the
/// classic "waiting bar" — in Material 3 clothes.
///
/// Two straight segments ease along the full-width track in opposite
/// directions (the primary left → right, the secondary right → left
/// 1.15 s behind), each stretching as it travels and shrinking as it
/// leaves: exactly MUI's Linear indeterminate keyframes, 2.1 s a cycle.
/// The M2 motion and timing are kept verbatim because that is the
/// pacing people read as "loading"; the surface is M3 — the 4dp rounded
/// line, the M3 track and the stop-indicator dot. A segment never runs
/// past the track's end, so the dot stays clean.
///
/// (`wavy` is accepted for API compatibility and ignored here: the
/// indeterminate bar is the running line, never a wave.)
fn linear_indeterminate_flat(now_ms: f64) -> AnyElement {
    let running = running_line(now_ms);
    // The stroke, the stop dot and the line's place, in the UI's scale.
    let scale = crate::scale::ui_scale();
    let mid = LINEAR_HEIGHT * scale / 2.0;
    let stroke = LINEAR_THICKNESS * scale;
    let stop = STOP_SIZE * scale;
    div()
        .relative()
        .w_full()
        .h(crate::scale::sx(LINEAR_HEIGHT))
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
                    let track_x1 = w - stop;

                    // The full-width track, ending where the stop dot
                    // takes over.
                    let mut track = stroked(stroke);
                    track.move_to(point(px(ox), px(oy + mid)));
                    track.line_to(point(px(ox + track_x1), px(oy + mid)));
                    if let Ok(path) = track.build() {
                        window.paint_path(path, color(ColorRole::SECONDARY_CONTAINER));
                    }

                    // The two travelling segments, kept inside the track.
                    for (left_pct, right_pct) in running {
                        let x0 = (track_x1 * left_pct / 100.0).clamp(0.0, track_x1);
                        let x1 = (track_x1 * right_pct / 100.0).clamp(0.0, track_x1);
                        if x1 - x0 < 0.5 {
                            continue;
                        }
                        let mut path = stroked(stroke);
                        path.move_to(point(px(ox + x0), px(oy + mid)));
                        path.line_to(point(px(ox + x1), px(oy + mid)));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color(ColorRole::PRIMARY));
                        }
                    }

                    paint_stop_dot(window, ox + w - stop / 2.0, oy + mid);
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .into_any_element()
}

/// The running line's two segments at `now_ms`: `[(left, right), (left,
/// right)]` as percentages of the track (the primary bar first). Pure,
/// so the M2 pacing is pinned by tests rather than by eye.
///
/// MUI's Linear indeterminate: a 2.1 s cycle in which each bar's edges
/// travel from their start to their end keyframe over the first 60 % and
/// hold for the rest, each bar under its own timing function, the
/// secondary bar starting 1.15 s into the cycle.
pub(crate) fn running_line(now_ms: f64) -> [(f32, f32); 2] {
    [
        running_bar(cycle_t(now_ms, 0.0), RunningBar::Primary),
        running_bar(cycle_t(now_ms, RUNNING_LINE_OFFSET_MS), RunningBar::Secondary),
    ]
}

/// The secondary bar starts this far into the cycle (MUI's 1.15 s delay
/// on the 2.1 s loop).
pub(crate) const RUNNING_LINE_OFFSET_MS: f64 = 1150.0;

/// One of the running line's two segments: MUI's keyframes — the left
/// and right EDGES' start → end positions, in percent of the track —
/// and the bar's own timing function.
///
/// MUI writes its keyframes with the CSS `left` / `right` properties,
/// where `right` is the distance from the container's right edge; the
/// tables here are already converted to edge coordinates
/// (`right edge = 100 − right`), so a segment is always
/// `left edge ≤ right edge` and never crosses over itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RunningBar {
    /// Enters from the left a third wide and grows to nine tenths as it
    /// leaves: `left: −35% → 100%`, `right: 100% → −90%`, under
    /// `cubic-bezier(0.65, 0.815, 0.735, 0.395)`.
    Primary,
    /// Follows as a bar twice the track's width that shrinks to a sliver
    /// on its way out: `left: −200% → 107%`, `right: 100% → −8%`, under
    /// `cubic-bezier(0.165, 0.84, 0.44, 1)`.
    Secondary,
}

impl RunningBar {
    /// MUI's `(left0, right0, left1, right1)` keyframes, as edge
    /// positions in percent of the track.
    fn keyframes(self) -> (f32, f32, f32, f32) {
        match self {
            Self::Primary => (-35.0, 0.0, 100.0, 190.0),
            Self::Secondary => (-200.0, 0.0, 107.0, 108.0),
        }
    }

    /// The bar's CSS timing function, as the bezier's control points.
    fn bezier(self) -> [f32; 4] {
        match self {
            Self::Primary => [0.65, 0.815, 0.735, 0.395],
            Self::Secondary => [0.165, 0.84, 0.44, 1.0],
        }
    }
}

/// The segment's eased `(left, right)` at `t` (0..1 through its cycle):
/// both edges travel together under the bar's own timing function for
/// the first 60 % of the cycle, then hold at the end keyframe.
pub(crate) fn running_bar(t: f32, bar: RunningBar) -> (f32, f32) {
    let (l0, r0, l1, r1) = bar.keyframes();
    let [x1, y1, x2, y2] = bar.bezier();
    // The CSS timing function governs the 0 % → 60 % stretch of the
    // cycle; the end keyframe then holds until the loop restarts.
    let p = if t >= 0.6 {
        1.0
    } else {
        crate::xml::motion::cubic_bezier(x1, y1, x2, y2, t / 0.6)
    };
    (l0 + (l1 - l0) * p, r0 + (r1 - r0) * p)
}

// ─── Shared paint helpers ───────────────────────────────────────────────────

/// The 4dp stop-indicator dot — a filled circle at (x, y), in the
/// active colour per the spec (StopColor = primary).
fn paint_stop_dot(window: &mut Window, x: f32, y: f32) {
    let radius = STOP_SIZE / 2.0 * crate::scale::ui_scale();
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
    (((now_ms + delay_ms) % CYCLE_MS) / CYCLE_MS) as f32
}

#[cfg(test)]
mod tests {
    // NOTE: no `use super::*` — this module's own `use gpui_kit::*` glob
    // rides along with it, and with test-support that glob carries
    // GPUI's `test` macro, which shadows the built-in #[test] and
    // recurses the compiler into a SIGSEGV (the kit's lib.rs note and
    // version.rs document the same trap). Import explicitly.
    use super::{
        cycle_t, running_bar, running_line, wave_amplitude_fraction, wave_phase, wave_y,
        RunningBar, RUNNING_LINE_OFFSET_MS,
    };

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

    // ── The M2 running line (the indeterminate bar) ─────────────────────

    /// A bar starts on its first keyframe, reaches its last one when
    /// the 60 % mark of the cycle hits, and holds there until the loop.
    #[test]
    fn running_bar_reaches_its_end_keyframes_and_holds() {
        for bar in [RunningBar::Primary, RunningBar::Secondary] {
            let (l0, r0, l1, r1) = bar.keyframes();
            let start = running_bar(0.0, bar);
            assert!(
                (start.0 - l0).abs() < 1e-3 && (start.1 - r0).abs() < 1e-3,
                "{bar:?} at 0: {start:?}"
            );
            for t in [0.6, 0.75, 1.0] {
                let end = running_bar(t, bar);
                assert!(
                    (end.0 - l1).abs() < 1e-3 && (end.1 - r1).abs() < 1e-3,
                    "{bar:?} at {t}: {end:?}"
                );
            }
        }
    }

    /// MUI's own numbers: the primary bar sweeps in from the left and
    /// the secondary follows 1.15 s into the 2.1 s cycle.
    #[test]
    fn running_line_follows_mui_timing() {
        // MUI's CSS keyframes converted to edge positions (right edge =
        // 100 − the CSS `right`), so the primary enters a third wide and
        // leaves nine tenths wide, and the secondary shrinks to a sliver.
        assert_eq!(RunningBar::Primary.keyframes(), (-35.0, 0.0, 100.0, 190.0));
        assert_eq!(
            RunningBar::Secondary.keyframes(),
            (-200.0, 0.0, 107.0, 108.0)
        );
        assert_eq!(RUNNING_LINE_OFFSET_MS, 1150.0);
        // At the cycle's start the primary bar is on its first keyframe
        // and the secondary is already 1.15 s into its own run.
        let [primary, secondary] = running_line(0.0);
        assert_eq!(primary, running_bar(0.0, RunningBar::Primary));
        assert_eq!(
            secondary,
            running_bar(cycle_t(0.0, RUNNING_LINE_OFFSET_MS), RunningBar::Secondary)
        );
        assert!(
            secondary.0 > -200.0,
            "the secondary bar has left its start: {secondary:?}"
        );
    }

    /// One loop is exactly 2.1 s: the same picture comes back.
    #[test]
    fn running_line_is_periodic() {
        let [p0, s0] = running_line(0.0);
        let [p1, s1] = running_line(2100.0);
        let [p2, s2] = running_line(4200.0);
        assert!((p0.0 - p1.0).abs() < 1e-3 && (p0.1 - p1.1).abs() < 1e-3);
        assert!((s0.0 - s1.0).abs() < 1e-3 && (s0.1 - s1.1).abs() < 1e-3);
        assert!((p0.0 - p2.0).abs() < 1e-3 && (s0.1 - s2.1).abs() < 1e-3);
    }

    /// What holds for MUI's pacing, sampled every frame (16 ms) across a
    /// whole cycle: a segment never crosses over itself (the bug the old
    /// bar had — it started inverted and invisible), the track carries a
    /// segment for most of the cycle (MUI's loop ends with a short pause
    /// before the primary bar re-enters — about a seventh of it), and
    /// while a segment is on the track the picture never freezes between
    /// two neighbouring frames.
    #[test]
    fn running_line_keeps_mui_pacing() {
        let visible = |(left, right): (f32, f32)| (right.min(100.0) - left.max(0.0)).max(0.0);
        let mut previous: Option<[(f32, f32); 2]> = None;
        let (mut inverted, mut blank, mut frozen, mut samples) = (0, 0, 0, 0);
        let mut ms = 0.0;
        while ms < 2100.0 {
            let bars = running_line(ms);
            samples += 1;
            if bars.iter().any(|(left, right)| right < left) {
                inverted += 1;
            }
            let on_track = bars.iter().any(|b| visible(*b) >= 1.0);
            if !on_track {
                blank += 1;
            }
            if let Some(prev) = previous {
                let same = bars
                    .iter()
                    .zip(prev.iter())
                    .all(|(a, b)| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4);
                if same && on_track {
                    frozen += 1;
                }
            }
            previous = Some(bars);
            ms += 16.0;
        }
        assert!(samples > 120);
        assert_eq!(inverted, 0, "a segment crossed over itself");
        assert_eq!(
            frozen, 0,
            "the picture froze while a segment was on the track"
        );
        let blank_share = blank as f32 / samples as f32;
        assert!(
            (0.05..=0.25).contains(&blank_share),
            "the pause before the loop restarts should be about a seventh of the cycle, got {blank_share:.2}"
        );
    }
}
