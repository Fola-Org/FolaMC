package org.fola.folamc.ui;

import android.view.View;
import android.view.ViewGroup;
import android.view.animation.Interpolator;
import android.view.animation.PathInterpolator;

/**
 * The Material 3 Expressive motion system — the Android voice of the
 * desktop's M3Motion (spring physics) and root morphing transitions.
 *
 * The spring tokens come from m3.material.io/styles/motion/overview/specs:
 * expressive springs resolve to these cubic-bezier curves + durations when
 * a platform can't run the physical oscillator (framework Views can't, so
 * Google publishes the conversions — we use them verbatim):
 *
 *   expressive fast spatial     (0.42, 1.67, 0.21, 0.90)  350 ms
 *   expressive default spatial  (0.38, 1.21, 0.22, 1.00)  500 ms
 *   expressive slow spatial     (0.39, 1.29, 0.35, 0.98)  650 ms
 *   expressive fast effects     (0.31, 0.94, 0.34, 1.00)  150 ms
 *   expressive default effects  (0.34, 0.80, 0.34, 1.00)  200 ms
 *   expressive slow effects     (0.34, 0.88, 0.34, 1.00)  300 ms
 *   standard default spatial    (0.27, 1.06, 0.18, 1.00)  500 ms
 *
 * The >1 control points overshoot — that's the expressive "bounce" the
 * desktop gets from damping 0.8/0.6 springs.
 *
 * Every entry point checks {@link #seen}: the UI test harness flips it on
 * so renders snapshot the settled end state deterministically.
 */
public final class Motion {

    private Motion() {
    }

    // ------------------------------------------------------------ tokens

    /** Expressive default spatial — page/section entrances (500 ms). */
    public static final Interpolator EXPRESSIVE_SPATIAL =
            path(0.38f, 1.21f, 0.22f, 1.00f);
    /** Expressive fast spatial — shared-axis screens, tab switches (350 ms). */
    public static final Interpolator EXPRESSIVE_SPATIAL_FAST =
            path(0.42f, 1.67f, 0.21f, 0.90f);
    /** Expressive slow spatial — fullscreen layers (650 ms). */
    public static final Interpolator EXPRESSIVE_SPATIAL_SLOW =
            path(0.39f, 1.29f, 0.35f, 0.98f);
    /** Expressive default effects — fades, small pops (200 ms). */
    public static final Interpolator EXPRESSIVE_EFFECTS =
            path(0.34f, 0.80f, 0.34f, 1.00f);
    /** Expressive fast effects — press, quick state flips (150 ms). */
    public static final Interpolator EXPRESSIVE_EFFECTS_FAST =
            path(0.31f, 0.94f, 0.34f, 1.00f);
    /** Standard default spatial — nav indicator, subtle moves (500 ms). */
    public static final Interpolator STANDARD_SPATIAL =
            path(0.27f, 1.06f, 0.18f, 1.00f);
    /** Expressive bouncy spatial — the M3E low-damping tier (damping 0.65,
     *  desktop xml/motion.rs EXPRESSIVE_BOUNCY_SPATIAL): step rows, hero
     *  blocks and cards land with a visible jelly overshoot (600 ms). */
    public static final Interpolator EXPRESSIVE_BOUNCY =
            path(0.34f, 1.56f, 0.28f, 1.00f);

    public static final int T_FAST = 150;
    public static final int T_EFFECTS = 200;
    public static final int T_SPATIAL_FAST = 350;
    public static final int T_SPATIAL = 500;
    public static final int T_SPATIAL_SLOW = 650;
    public static final int T_BOUNCY = 600;

    /** The M3E press scale (the whole component leans into the touch). */
    public static final float PRESS_SCALE = 0.96f;
    /** Shared-axis slide distance (dp) for screen transitions. */
    public static final int AXIS_SLIDE_DP = 30;

    /**
     * Render harness mode: every helper applies its end state immediately
     * and starts no animator, so PNG snapshots are the settled UI.
     */
    public static boolean seen = false;

    /** Per-view entrance generations — only the latest watchdog may snap. */
    private static final java.util.Map<View, long[]> GENERATIONS =
            new java.util.WeakHashMap<View, long[]>();

    /**
     * Start an entrance's animator only once the view is actually in a
     * window — a ViewPropertyAnimator started on a detached view (a tab's
     * reload() runs while the tab is still outside contentFrame) is
     * dropped when the view is attached and laid out a moment later, and
     * the view stays stuck at the alpha(0) the caller just wrote: ghost
     * pages, rows invisible yet reserving their space, dimmed lists
     * (recorded on device 2026-12-24). Defer the start to the view's own
     * queue and keep a watchdog: if the entrance still hasn't settled a
     * beat after its token duration, snap the view to rest — a page that
     * never finishes its entrance is worse than skipping the entrance.
     */
    private static void startWhenReady(final View view, final long totalMs,
            final Runnable animation, final Runnable rest) {
        final long[] gen = GENERATIONS.get(view);
        final long next = (gen == null ? 0 : gen[0]) + 1;
        GENERATIONS.put(view, new long[]{next});
        final Runnable start = new Runnable() {
            @Override
            public void run() {
                animation.run();
            }
        };
        if (view.isAttachedToWindow() && view.getWidth() > 0) {
            start.run();
        } else {
            view.post(start);
        }
        view.postDelayed(new Runnable() {
            @Override
            public void run() {
                long[] current = GENERATIONS.get(view);
                if (current == null || current[0] != next) {
                    return; // a newer entrance owns this view now
                }
                if (rest != null) {
                    rest.run();
                }
            }
        }, totalMs + 600);
    }

    private static Interpolator path(float x1, float y1, float x2, float y2) {
        try {
            return new PathInterpolator(x1, y1, x2, y2);
        } catch (Throwable t) {
            // Degrade to linear rather than crash on a future platform cut.
            return new Interpolator() {
                @Override
                public float getInterpolation(float input) {
                    return input;
                }
            };
        }
    }

    // -------------------------------------------------- shared-axis screens

    /**
     * M3 shared-axis X entrance for a fullscreen screen change
     * (Login -> Mode select -> Main and back). The incoming screen slides
     * from 30% of the travel direction while fading in.
     */
    public static void screenIn(View incoming, boolean forward) {
        if (incoming == null) {
            return;
        }
        int w = incoming.getResources().getDisplayMetrics().widthPixels;
        int dx = Ui.dp(incoming.getContext(), AXIS_SLIDE_DP);
        incoming.setTranslationX(forward ? dx : -dx);
        incoming.setAlpha(0f);
        if (seen) {
            incoming.setTranslationX(0f);
            incoming.setAlpha(1f);
            return;
        }
        startWhenReady(incoming, T_SPATIAL_FAST,
                new Runnable() {
                    @Override
                    public void run() {
                        incoming.animate()
                                .translationX(0f).alpha(1f)
                                .setDuration(T_SPATIAL_FAST)
                                .setInterpolator(EXPRESSIVE_SPATIAL_FAST)
                                .start();
                    }
                },
                new Runnable() {
                    @Override
                    public void run() {
                        incoming.setTranslationX(0f);
                        incoming.setAlpha(1f);
                    }
                });
    }

    /** Exit-side slide for a screen being replaced (before removal). */
    public static void screenOut(final View outgoing, boolean forward) {
        if (outgoing == null || seen) {
            return;
        }
        int dx = Ui.dp(outgoing.getContext(), AXIS_SLIDE_DP);
        outgoing.animate()
                .translationX(forward ? -dx : dx).alpha(0f)
                .setDuration(T_SPATIAL_FAST)
                .setInterpolator(EXPRESSIVE_SPATIAL_FAST)
                .start();
    }

    /**
     * Tab entrance inside the shell: direction follows the nav delta so
     * moving right pushes content left, exactly like the desktop rail.
     */
    public static void tabIn(View incoming, int delta) {
        if (incoming == null) {
            return;
        }
        int dx = Ui.dp(incoming.getContext(), AXIS_SLIDE_DP);
        incoming.setTranslationX(delta == 0 ? 0 : (delta > 0 ? dx : -dx));
        incoming.setAlpha(delta == 0 ? 1f : 0.4f);
        if (seen || delta == 0) {
            incoming.setTranslationX(0f);
            incoming.setAlpha(1f);
            return;
        }
        startWhenReady(incoming, T_SPATIAL_FAST,
                new Runnable() {
                    @Override
                    public void run() {
                        incoming.animate()
                                .translationX(0f).alpha(1f)
                                .setDuration(T_SPATIAL_FAST)
                                .setInterpolator(EXPRESSIVE_SPATIAL_FAST)
                                .start();
                    }
                },
                new Runnable() {
                    @Override
                    public void run() {
                        incoming.setTranslationX(0f);
                        incoming.setAlpha(1f);
                    }
                });
    }

    // ------------------------------------------------------------- stagger

    /**
     * Fade+rise stagger over a container's children — the desktop's
     * content_anim_progress per-row entrance. Children already at rest are
     * skipped so reloads don't re-fade everything.
     */
    public static void stagger(ViewGroup parent) {
        stagger(parent, 40);
    }

    public static void stagger(final ViewGroup parent, long stepMs) {
        if (parent == null) {
            return;
        }
        // The entrance must only start once the parent is actually in a
        // window. Views built in a constructor are detached at that point,
        // and a ViewPropertyAnimator started on a detached view can be
        // dropped when the view is attached and laid out a moment later —
        // leaving every child stuck at the alpha(0) this method just wrote.
        // Defer to the next frame so the animation runs on a laid-out view.
        if (!parent.isAttachedToWindow()) {
            parent.post(new Runnable() {
                @Override
                public void run() {
                    stagger(parent, stepMs);
                }
            });
            return;
        }
        final long step = stepMs;
        long base = 0;
        for (int i = 0; i < parent.getChildCount(); i++) {
            View child = parent.getChildAt(i);
            if (child == null) {
                continue;
            }
            float ty = Ui.dp(parent.getContext(), 16);
            child.setAlpha(0f);
            child.setTranslationY(ty);
            if (seen) {
                child.setAlpha(1f);
                child.setTranslationY(0f);
                continue;
            }
            final View target = child;
            target.animate()
                    .alpha(1f).translationY(0f)
                    .setStartDelay(base)
                    .setDuration(T_SPATIAL)
                    .setInterpolator(EXPRESSIVE_SPATIAL)
                    .start();
            base += step;
        }
        if (seen) {
            return;
        }
        // Watchdog: a tab removed mid-stagger (rapid switching) leaves its
        // cached rows at alpha(0); when the tab is re-attached the rows
        // would still be invisible yet reserving their space. One token
        // past the last child's finish, snap every straggler to rest.
        final int childCount = parent.getChildCount();
        final long totalMs = base + T_SPATIAL + 600;
        final long[] gen = GENERATIONS.get(parent);
        final long next = (gen == null ? 0 : gen[0]) + 1;
        GENERATIONS.put(parent, new long[]{next});
        parent.postDelayed(new Runnable() {
            @Override
            public void run() {
                long[] current = GENERATIONS.get(parent);
                if (current == null || current[0] != next) {
                    return; // a newer stagger owns this container
                }
                for (int i = 0; i < childCount; i++) {
                    View child = parent.getChildAt(i);
                    if (child == null || child.getAlpha() >= 1f) {
                        continue;
                    }
                    child.animate().cancel();
                    child.setAlpha(1f);
                    child.setTranslationY(0f);
                }
            }
        }, totalMs);
    }

    /** A single-view rise+fade entrance (hero blocks, cards). */
    public static void riseIn(final View view, final long delayMs) {
        if (view == null) {
            return;
        }
        float ty = Ui.dp(view.getContext(), 16);
        view.setAlpha(0f);
        view.setTranslationY(ty);
        if (seen) {
            view.setAlpha(1f);
            view.setTranslationY(0f);
            return;
        }
        startWhenReady(view, T_SPATIAL + delayMs,
                new Runnable() {
                    @Override
                    public void run() {
                        view.animate()
                                .alpha(1f).translationY(0f)
                                .setStartDelay(delayMs)
                                .setDuration(T_SPATIAL)
                                .setInterpolator(EXPRESSIVE_SPATIAL)
                                .start();
                    }
                },
                new Runnable() {
                    @Override
                    public void run() {
                        view.setAlpha(1f);
                        view.setTranslationY(0f);
                    }
                });
    }

    // ------------------------------------------------------------ bouncy

    /**
     * The M3E bouncy entrance (the desktop's EXPRESSIVE_BOUNCY_SPATIAL
     * step-row treatment): slide-up + fade with an unclamped overshoot
     * past the rest offset — rows land with the jelly wobble, never a
     * static pop. `delayMs` staggers rows 90 ms apart like the prepare
     * menu's cadence.
     */
    public static void bouncyIn(final View view, final long delayMs) {
        if (view == null) {
            return;
        }
        float ty = Ui.dp(view.getContext(), 8);
        view.setAlpha(0f);
        view.setTranslationY(ty);
        if (seen) {
            view.setAlpha(1f);
            view.setTranslationY(0f);
            return;
        }
        startWhenReady(view, T_BOUNCY + delayMs,
                new Runnable() {
                    @Override
                    public void run() {
                        view.animate()
                                .alpha(1f).translationY(0f)
                                .setStartDelay(delayMs)
                                .setDuration(T_BOUNCY)
                                .setInterpolator(EXPRESSIVE_BOUNCY)
                                .start();
                    }
                },
                new Runnable() {
                    @Override
                    public void run() {
                        view.setAlpha(1f);
                        view.setTranslationY(0f);
                    }
                });
    }

    // ------------------------------------------------------------- pressing

    /**
     * The M3E press treatment: the component scales to 0.96 while touched.
     * Returns false from the listener so clicks still fire.
     */
    public static void press(View view) {
        if (view == null || seen) {
            return;
        }
        view.setOnTouchListener(new View.OnTouchListener() {
            @Override
            public boolean onTouch(View v, android.view.MotionEvent event) {
                switch (event.getActionMasked()) {
                    case android.view.MotionEvent.ACTION_DOWN:
                        v.animate()
                                .scaleX(PRESS_SCALE).scaleY(PRESS_SCALE)
                                .setDuration(T_FAST)
                                .setInterpolator(EXPRESSIVE_EFFECTS_FAST)
                                .start();
                        break;
                    case android.view.MotionEvent.ACTION_UP:
                    case android.view.MotionEvent.ACTION_CANCEL:
                        v.animate()
                                .scaleX(1f).scaleY(1f)
                                .setDuration(T_FAST)
                                .setInterpolator(EXPRESSIVE_EFFECTS_FAST)
                                .start();
                        break;
                    default:
                        break;
                }
                return false;
            }
        });
    }

    // -------------------------------------------------------------- dialogs

    /**
     * Dialog content pop-in: scale 0.85 -> 1 with the expressive spatial
     * overshoot, plus the fade. Attach to the dialog's content root right
     * after show().
     */
    public static void popIn(final View content) {
        if (content == null) {
            return;
        }
        content.setScaleX(0.85f);
        content.setScaleY(0.85f);
        content.setAlpha(0f);
        if (seen) {
            content.setScaleX(1f);
            content.setScaleY(1f);
            content.setAlpha(1f);
            return;
        }
        startWhenReady(content, T_SPATIAL_FAST,
                new Runnable() {
                    @Override
                    public void run() {
                        content.animate()
                                .scaleX(1f).scaleY(1f).alpha(1f)
                                .setDuration(T_SPATIAL_FAST)
                                .setInterpolator(EXPRESSIVE_SPATIAL_FAST)
                                .start();
                    }
                },
                new Runnable() {
                    @Override
                    public void run() {
                        content.setScaleX(1f);
                        content.setScaleY(1f);
                        content.setAlpha(1f);
                    }
                });
    }

    /** Dialog exit: reverse of {@link #popIn}, then run the dismissal. */
    public static void popOut(final View content, final Runnable after) {
        if (content == null || seen) {
            if (after != null) {
                after.run();
            }
            return;
        }
        final long[] gen = GENERATIONS.get(content);
        final long next = (gen == null ? 0 : gen[0]) + 1;
        GENERATIONS.put(content, new long[]{next});
        content.animate()
                .scaleX(0.9f).scaleY(0.9f).alpha(0f)
                .setDuration(T_EFFECTS)
                .setInterpolator(EXPRESSIVE_EFFECTS)
                .withEndAction(new Runnable() {
                    @Override
                    public void run() {
                        if (after != null) {
                            after.run();
                        }
                    }
                })
                .start();
        content.postDelayed(new Runnable() {
            @Override
            public void run() {
                long[] current = GENERATIONS.get(content);
                if (current == null || current[0] != next) {
                    return;
                }
                if (content.getAlpha() > 0.05f) {
                    content.animate().cancel();
                    if (after != null) {
                        after.run();
                    }
                }
            }
        }, T_EFFECTS + 500);
    }

    /** A small springy pop for FABs, badges and nav pills. */
    public static void springIn(final View view) {
        if (view == null) {
            return;
        }
        view.setScaleX(0.6f);
        view.setScaleY(0.6f);
        view.setAlpha(0f);
        if (seen) {
            view.setScaleX(1f);
            view.setScaleY(1f);
            view.setAlpha(1f);
            return;
        }
        startWhenReady(view, T_SPATIAL,
                new Runnable() {
                    @Override
                    public void run() {
                        view.animate()
                                .scaleX(1f).scaleY(1f).alpha(1f)
                                .setDuration(T_SPATIAL)
                                .setInterpolator(EXPRESSIVE_SPATIAL_FAST)
                                .start();
                    }
                },
                new Runnable() {
                    @Override
                    public void run() {
                        view.setScaleX(1f);
                        view.setScaleY(1f);
                        view.setAlpha(1f);
                    }
                });
    }

    // ---------------------------------------------------------------- misc

    /**
     * Cross-fade a fullscreen layer out (scale up + fade, slow spatial),
     * then run the callback. The callback owns the removal so callers can
     * guard against a re-open racing the fade-out.
     *
     * The exit carries its own watchdog: a dropped animator would never
     * fire the end action and the layer would strand on screen (the
     * recorded ghost pages). If the fade hasn't settled a beat after the
     * token duration, run the callback anyway — it is the removal's
     * single owner, so a forced run is always safe.
     */
    public static void fadeOut(final View layer, final Runnable after) {
        if (layer == null) {
            return;
        }
        if (seen) {
            if (after != null) {
                after.run();
            }
            return;
        }
        final long[] gen = GENERATIONS.get(layer);
        final long next = (gen == null ? 0 : gen[0]) + 1;
        GENERATIONS.put(layer, new long[]{next});
        layer.animate()
                .alpha(0f).scaleX(1.04f).scaleY(1.04f)
                .setDuration(T_SPATIAL_SLOW)
                .setInterpolator(EXPRESSIVE_SPATIAL_SLOW)
                .withEndAction(new Runnable() {
                    @Override
                    public void run() {
                        if (after != null) {
                            after.run();
                        }
                    }
                })
                .start();
        layer.postDelayed(new Runnable() {
            @Override
            public void run() {
                long[] current = GENERATIONS.get(layer);
                if (current == null || current[0] != next) {
                    return; // a newer transition owns this layer
                }
                if (layer.getAlpha() > 0.05f) {
                    layer.animate().cancel();
                    if (after != null) {
                        after.run();
                    }
                }
            }
        }, T_SPATIAL_SLOW + 600);
    }

    /** Undo a fade-out in place (re-open while the exit was running). */
    public static void reset(View layer) {
        if (layer == null) {
            return;
        }
        layer.animate().cancel();
        layer.setAlpha(1f);
        layer.setScaleX(1f);
        layer.setScaleY(1f);
        layer.setTranslationX(0f);
        layer.setTranslationY(0f);
    }
}
