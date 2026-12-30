package org.fola.folamc.ui;

import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.drawable.Animatable;
import android.graphics.drawable.Drawable;
import android.view.View;
import android.view.animation.LinearInterpolator;

/**
 * The M3 Expressive circular progress indicator — the Android voice of
 * the desktop kit's {@code gui/progress.rs m3e_circular_indicator}:
 *
 * <ul>
 *   <li>a visible {@code secondaryContainer} track ring;
 *   <li><b>indeterminate</b> (fraction &le; 0): a round-capped ~270&deg;
 *       arc riding the track, one calm lap per 1400 ms — the M3 cadence,
 *       not a flicker-whirl;
 *   <li><b>determinate</b>: the sweep is value &times; 360&deg;, parked at
 *       12 o'clock on the same track (no rotation) — a real progress
 *       gauge, minimum sweep 2&deg;.
 * </ul>
 *
 * Compact in-dialog sizes (below 40dp) keep the kit's size/10 stroke so a
 * 22dp step-row indicator stays readable, and the arc shares one radius
 * with its track (the M3 compact spec — no gap at tiny sizes). Rings are
 * painted as fine polylines, exactly like the kit's canvas paths.
 */
public final class CircularProgress extends Drawable implements Animatable {

    /** One calm rotation lap (ms) — the M3 cadence. */
    private static final int LAP_MS = 1400;
    /** The harness frame: a fixed quarter-turn so renders are identical. */
    private static final long HARNESS_MS = 350L;
    /** Arc sampling: one polyline point every 5 degrees (the kit's rate). */
    private static final float STEP_DEG = 5f;

    private final Paint track = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint active = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path ring = new Path();

    private float fraction;
    private ValueAnimator animator;
    private boolean running;

    /** Pinned to the launcher's density (Ui.dp's scale): the ring is
     *  sized against a host laid out at 1.5 px/dp, not the device's. */
    private final float density = Ui.TARGET_DENSITY;

    public CircularProgress(Context context, int primary, int secondaryContainer) {
        track.setColor(secondaryContainer);
        track.setStyle(Paint.Style.STROKE);
        track.setStrokeCap(Paint.Cap.ROUND);
        track.setStrokeJoin(Paint.Join.ROUND);
        active.setColor(primary);
        active.setStyle(Paint.Style.STROKE);
        active.setStrokeCap(Paint.Cap.ROUND);
        active.setStrokeJoin(Paint.Join.ROUND);
    }

    /** The progress value; &le; 0 renders the indeterminate spin. */
    public void setFraction(float value) {
        fraction = Math.max(0f, Math.min(1f, value));
        invalidateSelf();
    }

    /** Keep the ring spinning while it is on screen. */
    public void attach(View host) {
        if (Motion.seen || animator != null) {
            return;
        }
        animator = ValueAnimator.ofFloat(0f, 1f);
        animator.setDuration(Long.MAX_VALUE);
        animator.setInterpolator(new LinearInterpolator());
        animator.addUpdateListener(new ValueAnimator.AnimatorUpdateListener() {
            @Override
            public void onAnimationUpdate(ValueAnimator animation) {
                invalidateSelf();
            }
        });
        start();
    }

    @Override
    public void start() {
        if (animator != null && !running) {
            animator.start();
            running = true;
        }
    }

    @Override
    public void stop() {
        if (animator != null && running) {
            animator.cancel();
            running = false;
        }
    }

    @Override
    public boolean isRunning() {
        return running;
    }

    @Override
    public void draw(Canvas canvas) {
        float side = Math.min(getBounds().width(), getBounds().height());
        if (side <= 2f) {
            return;
        }
        // The harness renders one settled frame — a fixed clock keeps the
        // snapshot deterministic; on a device the live clock drives the lap.
        long now = Motion.seen ? HARNESS_MS : System.currentTimeMillis();

        // The spec strokes: 4dp at >=40dp, size/10 (min 2.5dp) compact.
        float stroke = side >= 50f * density ? 8f * density
                : side >= 40f * density ? 4f * density
                : Math.max(2.5f * density, side * 0.1f);
        float trackStroke = side >= 40f * density ? 4f * density : stroke * 0.8f;
        track.setStrokeWidth(trackStroke);
        active.setStrokeWidth(stroke);

        float cx = getBounds().centerX();
        float cy = getBounds().centerY();
        float twoPi = (float) (Math.PI * 2.0);

        // Compact sizes share ONE radius (the arc rides its track); spec
        // sizes give the active arc its own radius inside the track with
        // the 1.6dp clearance.
        float rTrack;
        float rActive;
        if (side >= 40f * density) {
            rTrack = side / 2f - trackStroke / 2f - density;
            rActive = rTrack - trackStroke / 2f - 1.6f * density - stroke / 2f;
        } else {
            rTrack = side / 2f - Math.max(stroke, trackStroke) / 2f - density;
            rActive = rTrack;
        }

        // The track: a full stroked circle (a 72-point polyline, like the
        // kit's canvas ring).
        ring.reset();
        for (int i = 0; i <= 72; i++) {
            float a = i * 5f / 360f * twoPi;
            float x = cx + rTrack * (float) Math.cos(a);
            float y = cy + rTrack * (float) Math.sin(a);
            if (i == 0) {
                ring.moveTo(x, y);
            } else {
                ring.lineTo(x, y);
            }
        }
        canvas.drawPath(ring, track);

        // The active arc: rotating indeterminate sweep or the parked
        // determinate gauge.
        float startDeg;
        float sweepDeg;
        if (fraction > 0f) {
            startDeg = -90f;
            sweepDeg = Math.max(2f, 360f * fraction);
        } else {
            startDeg = ((now % LAP_MS) / (float) LAP_MS) * 360f;
            sweepDeg = 270f;
        }
        ring.reset();
        int steps = Math.max(8, (int) Math.ceil(sweepDeg / STEP_DEG));
        for (int i = 0; i <= steps; i++) {
            float deg = startDeg + sweepDeg * i / (float) steps;
            float a = deg / 360f * twoPi;
            float x = cx + rActive * (float) Math.cos(a);
            float y = cy + rActive * (float) Math.sin(a);
            if (i == 0) {
                ring.moveTo(x, y);
            } else {
                ring.lineTo(x, y);
            }
        }
        canvas.drawPath(ring, active);
    }

    @Override
    public void setAlpha(int alpha) {
        track.setAlpha(alpha);
        active.setAlpha(alpha);
    }

    @Override
    public void setColorFilter(ColorFilter colorFilter) {
        track.setColorFilter(colorFilter);
        active.setColorFilter(colorFilter);
    }

    @Override
    public int getOpacity() {
        return PixelFormat.TRANSLUCENT;
    }
}
