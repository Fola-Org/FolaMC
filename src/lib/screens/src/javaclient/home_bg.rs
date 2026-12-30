//! Home page background animation: Material 3 Expressive shapes that rotate
//! slowly and randomly appear around the page, painted behind the content at
//! low opacity so the Home tab feels alive but stays readable.
//!
//! Perf rules (SUPER CHECK): the animation only ticks while the Home tab is
//! visible (see `JavaClientView::tick_motions`), the shape list is fixed
//! (no allocation per frame beyond the paint closure capture), and every
//! paint is a cached-path `paint_path` call.

use super::*;
use crate::scale::sx;
use gpui_kit_material::shapes::{ShapeFrame, ShapeKind};

/// How many decorative shapes live on the page.
const SHAPE_COUNT: usize = 11;
/// The theme roles the shapes cycle through, so the field follows every
/// palette, mode and custom colour.
const ROLES: [ColorRole; 5] = [
    ColorRole::PRIMARY,
    ColorRole::PRIMARY_CONTAINER,
    ColorRole::SECONDARY_CONTAINER,
    ColorRole::TERTIARY_CONTAINER,
    ColorRole::SECONDARY,
];

/// One decorative shape and its lifecycle.
struct BgShape {
    kind: ShapeKind,
    /// Position as a fraction of the page (0..1).
    x: f32,
    y: f32,
    /// Side length in px.
    size: f32,
    rotation_degrees: f32,
    /// Clockwise turn per second.
    rot_speed: f32,
    /// Drift per second, in fractions of the page.
    drift_x: f32,
    drift_y: f32,
    /// Lifecycle phase 0..1 (fade in, live, fade out, respawn).
    phase: f32,
    /// Phase units per second.
    phase_speed: f32,
    role: ColorRole,
    /// Peak alpha (kept low so content stays readable).
    alpha: f32,
}

impl BgShape {
    /// The shape's on-screen alpha: fade in for the first 25% of its life,
    /// fade out over the last 25%.
    fn alpha_now(&self) -> f32 {
        let fade = if self.phase < 0.25 {
            self.phase / 0.25
        } else if self.phase > 0.75 {
            (1.0 - self.phase) / 0.25
        } else {
            1.0
        };
        self.alpha * fade
    }
}

/// Tiny deterministic RNG (xorshift) so the field is stable per launch.
struct Rng(u32);

impl Rng {
    fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / ((1u32 << 24) as f32)
    }
}

/// The rotating M3 Expressive shape field for the Home background.
pub(super) struct HomeBackground {
    shapes: Vec<BgShape>,
    last_ms: f64,
}

impl HomeBackground {
    pub fn new(seed: u32, now_ms: f64) -> Self {
        let mut rng = Rng(seed | 1);
        let kinds = [
            ShapeKind::Cookie12Sided,
            ShapeKind::Clover4Leaf,
            ShapeKind::Sunny,
            ShapeKind::SoftBurst,
            ShapeKind::Flower,
            ShapeKind::Puffy,
            ShapeKind::Ghostish,
            ShapeKind::Cookie9Sided,
            ShapeKind::Boom,
            ShapeKind::PixelCircle,
            ShapeKind::Clover8Leaf,
        ];
        let shapes = (0..SHAPE_COUNT)
            .map(|i| {
                let kind = kinds[i % kinds.len()];
                let alpha = 0.05 + rng.next_f32() * 0.05;
                BgShape {
                    kind,
                    x: 0.04 + rng.next_f32() * 0.92,
                    y: 0.04 + rng.next_f32() * 0.92,
                    size: 56.0 + rng.next_f32() * 150.0,
                    rotation_degrees: rng.next_f32() * 360.0,
                    rot_speed: 6.0 + rng.next_f32() * 16.0,
                    drift_x: (rng.next_f32() - 0.5) * 0.012,
                    drift_y: (rng.next_f32() - 0.5) * 0.010,
                    phase: rng.next_f32(),
                    phase_speed: 0.05 + rng.next_f32() * 0.06,
                    role: ROLES[i % ROLES.len()],
                    alpha,
                }
            })
            .collect();
        Self {
            shapes,
            last_ms: now_ms,
        }
    }

    /// Advance the field. Returns true while animating (always — this is an
    /// ambient background; the caller only ticks it on the Home tab).
    pub fn tick(&mut self, now_ms: f64) -> bool {
        let dt = if self.last_ms <= 0.0 {
            0.016
        } else {
            ((now_ms - self.last_ms) / 1000.0).clamp(0.0, 0.1) as f32
        };
        self.last_ms = now_ms;

        let mut rng = Rng((now_ms as u32) | 1);
        for s in &mut self.shapes {
            s.rotation_degrees = (s.rotation_degrees + s.rot_speed * dt) % 360.0;
            s.x = (s.x + s.drift_x * dt).clamp(0.02, 0.98);
            s.y = (s.y + s.drift_y * dt).clamp(0.02, 0.98);
            s.phase += s.phase_speed * dt;
            if s.phase >= 1.0 {
                // Respawn somewhere new so shapes randomly appear around
                // the page.
                s.phase %= 1.0;
                s.x = 0.04 + rng.next_f32() * 0.92;
                s.y = 0.04 + rng.next_f32() * 0.92;
                s.size = 56.0 + rng.next_f32() * 150.0;
                s.alpha = 0.05 + rng.next_f32() * 0.05;
            }
        }
        true
    }

    /// The paint layer: absolute, inset 0, behind the page content.
    pub fn render(&self) -> impl IntoElement {
        // Snapshot of the current field, painted once per frame.
        let field: Vec<(ShapeKind, f32, f32, f32, f32, ColorRole, f32)> = self
            .shapes
            .iter()
            .map(|s| {
                (
                    s.kind,
                    s.x,
                    s.y,
                    f32::from(sx(s.size)),
                    s.rotation_degrees,
                    s.role,
                    s.alpha_now(),
                )
            })
            .collect();

        div().absolute().inset_0().overflow_hidden().child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    for (kind, fx, fy, size, rot, role, alpha) in &field {
                        if *alpha < 0.004 {
                            continue;
                        }
                        let mut center = bounds.origin;
                        center.x = center.x + px(fx * w);
                        center.y = center.y + px(fy * h);
                        let frame = ShapeFrame {
                            rotation_degrees: *rot,
                            ..ShapeFrame::still(*kind)
                        };
                        if let Some(path) = frame.path(center, *size) {
                            window.paint_path(path, color(*role).opacity(alpha.clamp(0.0, 1.0)));
                        }
                    }
                },
            )
            .size_full(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{HomeBackground, ROLES, SHAPE_COUNT};

    #[test]
    fn every_shape_takes_a_role_from_the_table_and_the_cycle_covers_them_all() {
        let background = HomeBackground::new(7, 0.0);
        assert_eq!(background.shapes.len(), SHAPE_COUNT);
        for shape in &background.shapes {
            assert!(ROLES.contains(&shape.role), "{:?}", shape.role);
        }
        for role in ROLES {
            assert!(background.shapes.iter().any(|shape| shape.role == role), "{role:?}");
        }
    }
}
