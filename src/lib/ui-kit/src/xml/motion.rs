//! Material 3 Expressive motion tokens for the declarative XML screens.
//!
//! M3 Expressive defines motion as *springs*, and publishes the
//! cubic-bezier + duration pair each spring resolves to on platforms that
//! cannot run a physical oscillator. Both voices live here:
//!
//! - [`token`] / [`easing`] — the bezier + duration pair the XML renderer
//!   feeds to GPUI's `Animation` (`with_animation`).
//! - [`spring_policy`] — the matching physical spring (`Spring`) for hosts
//!   that drive a value with `gpui_kit::base::spring` instead.
//!
//! The four tokens the launcher's XML files reference by name:
//!
//! | token | bezier | duration |
//! | --- | --- | --- |
//! | `expressive_fast_spatial` | 0.42, 1.67, 0.21, 0.90 | 350 ms |
//! | `expressive_default_spatial` | 0.38, 1.21, 0.22, 1.00 | 500 ms |
//! | `expressive_slow_spatial` | 0.39, 1.29, 0.35, 0.98 | 650 ms |
//! | `expressive_fast_effects` | 0.31, 0.94, 0.34, 1.00 | 150 ms |
//!
//! The `> 1` control points are the expressive overshoot: the curve travels
//! past 1.0 and settles back, which is the "bounce" a damped spring produces.

use std::time::Duration;

use gpui_kit::base::Spring;

/// One M3 Expressive motion token.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionToken {
    /// Duration of the resolved curve, in milliseconds.
    pub duration_ms: u64,
    /// CSS-style cubic-bezier control points (x1, y1, x2, y2).
    pub bezier: [f32; 4],
    /// The spring response the bezier pair was resolved from, in milliseconds.
    pub spring_response_ms: u64,
    /// The spring damping ratio the bezier pair was resolved from.
    pub spring_damping: f32,
}

/// Shared-axis screen changes, tab switches, quick entrances.
pub const EXPRESSIVE_FAST_SPATIAL: MotionToken = MotionToken {
    duration_ms: 350,
    bezier: [0.42, 1.67, 0.21, 0.90],
    spring_response_ms: 350,
    spring_damping: 0.80,
};

/// Page and section entrances — the default expressive spatial curve.
pub const EXPRESSIVE_DEFAULT_SPATIAL: MotionToken = MotionToken {
    duration_ms: 500,
    bezier: [0.38, 1.21, 0.22, 1.00],
    spring_response_ms: 500,
    spring_damping: 0.80,
};

/// Fullscreen layers and large shape morphs.
pub const EXPRESSIVE_SLOW_SPATIAL: MotionToken = MotionToken {
    duration_ms: 650,
    bezier: [0.39, 1.29, 0.35, 0.98],
    spring_response_ms: 650,
    spring_damping: 0.80,
};

/// Press feedback, quick state flips, small fades.
pub const EXPRESSIVE_FAST_EFFECTS: MotionToken = MotionToken {
    duration_ms: 150,
    bezier: [0.31, 0.94, 0.34, 1.00],
    spring_response_ms: 150,
    spring_damping: 1.00,
};

/// The M3E *bouncy* tier: a spring with lower damping (0.65) whose
/// overshoot is deliberately visible — hero blocks, cards and step rows
/// land with a little jelly wobble instead of just settling. Same family
/// as the spatial tokens, one damping step springier.
pub const EXPRESSIVE_BOUNCY_SPATIAL: MotionToken = MotionToken {
    duration_ms: 600,
    bezier: [0.34, 1.56, 0.28, 1.00],
    spring_response_ms: 600,
    spring_damping: 0.65,
};

/// Every built-in token, in declaration order.
pub const BUILTIN_TOKENS: [(&str, MotionToken); 5] = [
    ("expressive_fast_spatial", EXPRESSIVE_FAST_SPATIAL),
    ("expressive_default_spatial", EXPRESSIVE_DEFAULT_SPATIAL),
    ("expressive_slow_spatial", EXPRESSIVE_SLOW_SPATIAL),
    ("expressive_fast_effects", EXPRESSIVE_FAST_EFFECTS),
    ("expressive_bouncy_spatial", EXPRESSIVE_BOUNCY_SPATIAL),
];

/// Look up a built-in token by name.
pub fn token(name: &str) -> Option<MotionToken> {
    BUILTIN_TOKENS
        .iter()
        .find(|(id, _)| *id == name)
        .map(|(_, token)| *token)
}

/// The easing curve for a token, ready for `Animation::with_easing`.
///
/// The result is intentionally not clamped: the expressive curves overshoot
/// past 1.0, and that overshoot is the bounce.
pub fn easing(token: MotionToken) -> impl Fn(f32) -> f32 + 'static {
    let [x1, y1, x2, y2] = token.bezier;
    move |t| cubic_bezier(x1, y1, x2, y2, t)
}

/// The physical spring matching a token, for `gpui_kit::base::spring`.
pub fn spring_policy(token: MotionToken) -> Spring {
    Spring::new(Duration::from_millis(token.spring_response_ms)).with_damping(token.spring_damping)
}

/// A CSS `cubic-bezier(x1, y1, x2, y2)` sampler.
///
/// `t` is progress along x, so the curve parameter is solved for `x(s) = t`
/// before y is sampled — otherwise the curve reads far slower than the same
/// control points do in CSS.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let (cx, cy) = (3.0 * x1, 3.0 * y1);
    let (bx, by) = (3.0 * (x2 - x1) - cx, 3.0 * (y2 - y1) - cy);
    let (ax, ay) = (1.0 - cx - bx, 1.0 - cy - by);

    let sample_x = |s: f32| ((ax * s + bx) * s + cx) * s;
    let sample_y = |s: f32| ((ay * s + by) * s + cy) * s;
    let slope_x = |s: f32| (3.0 * ax * s + 2.0 * bx) * s + cx;

    // Newton-Raphson first (the curve is smooth and monotonic in x for the
    // M3 control points), bisection as the fallback.
    let mut s = t;
    for _ in 0..8 {
        let error = sample_x(s) - t;
        if error.abs() < 1e-6 {
            return sample_y(s);
        }
        let slope = slope_x(s);
        if slope.abs() < 1e-6 {
            break;
        }
        s = (s - error / slope).clamp(0.0, 1.0);
    }

    let (mut low, mut high) = (0.0f32, 1.0f32);
    s = t;
    for _ in 0..32 {
        let x = sample_x(s);
        if (x - t).abs() < 1e-6 {
            break;
        }
        if x < t {
            low = s;
        } else {
            high = s;
        }
        s = (low + high) / 2.0;
    }
    sample_y(s)
}

#[cfg(test)]
mod tests {
    // Import explicitly, no globs: GPUI's `test` attribute macro shadows
    // Rust's built-in `#[test]` when glob-imported (see xml/render.rs).
    use super::{
        easing, spring_policy, token, MotionToken, BUILTIN_TOKENS, EXPRESSIVE_BOUNCY_SPATIAL,
        EXPRESSIVE_DEFAULT_SPATIAL, EXPRESSIVE_FAST_EFFECTS, EXPRESSIVE_FAST_SPATIAL,
        EXPRESSIVE_SLOW_SPATIAL,
    };

    #[test]
    fn built_in_tokens_resolve_by_name() {
        assert_eq!(
            token("expressive_fast_spatial"),
            Some(EXPRESSIVE_FAST_SPATIAL)
        );
        assert_eq!(
            token("expressive_default_spatial"),
            Some(EXPRESSIVE_DEFAULT_SPATIAL)
        );
        assert_eq!(
            token("expressive_slow_spatial"),
            Some(EXPRESSIVE_SLOW_SPATIAL)
        );
        assert_eq!(
            token("expressive_fast_effects"),
            Some(EXPRESSIVE_FAST_EFFECTS)
        );
        assert_eq!(token("standard_spatial"), None);
    }

    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        for (_, token) in BUILTIN_TOKENS {
            let ease = easing(token);
            assert!((ease(0.0) - 0.0).abs() < 1e-3, "{token:?} at 0");
            assert!((ease(1.0) - 1.0).abs() < 1e-3, "{token:?} at 1");
        }
    }

    #[test]
    fn spatial_tokens_overshoot() {
        // The expressive bounce: the curve must travel past 1.0 somewhere in
        // the middle of the run, then settle back to 1.0.
        for (_, token) in [
            ("fast", EXPRESSIVE_FAST_SPATIAL),
            ("default", EXPRESSIVE_DEFAULT_SPATIAL),
            ("slow", EXPRESSIVE_SLOW_SPATIAL),
        ] {
            let ease = easing(token);
            let peak = (1..=99)
                .map(|step| ease(step as f32 / 100.0))
                .fold(0.0f32, f32::max);
            assert!(peak > 1.0, "{token:?} never overshoots");
        }
    }
}
