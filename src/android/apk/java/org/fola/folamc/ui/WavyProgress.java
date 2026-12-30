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
 * The M3 Expressive linear progress indicator — the Android voice of the
 * desktop kit's {@code gui/progress.rs m3e_linear_indicator}, painted to
 * the same spec numbers:
 *
 * <ul>
 *   <li>a straight 4dp {@code secondaryContainer} track, rounded ends;
 *   <li><b>indeterminate</b> (fraction &le; 0.02): the MUI two-bar run —
 *       two primary segments sliding from past-the-left to past-the-right
 *       on the CSS ease-in-out curve, the second offset 1150 ms;
 *   <li>a <b>determinate fill stays flat below 5%</b>, and from 5% the
 *       wave eases in — amplitude ramps 0&rarr;3dp across 5%&rarr;15%;
 *   <li>the wave rides the spec numbers: 4dp stroke, 3dp amplitude, 40dp
 *       wavelength (&asymp;10dp total height), round caps and joins, and
 *       crawls one wavelength per 1.6 s — the travelling-crest feel at
 *       unchanged pacing.
 * </ul>
 *
 * The phase is anchored to the fill's left edge (the wave rides with the
 * fill instead of sliding under it). Attach to a host view with
 * {@link #attach(View)} so the drawable keeps invalidating while it
 * animates; the render harness ({@link Motion#seen}) gets one settled
 * frame instead.
 */
public final class WavyProgress extends Drawable implements Animatable {

    /** The stroke height (dp). */
    private static final int STROKE_DP = 4;
    /** Full wave amplitude (dp) — ramps in from 5% progress. */
    private static final int AMP_DP = 3;
    /** The wavelength (dp). */
    private static final int LAMBDA_DP = 40;
    /** Total height (dp) — stroke + both crests. */
    private static final int HEIGHT_DP = 10;
    /** The wave drift period (ms per wavelength of crawl). */
    private static final int DRIFT_MS = 1600;
    /** The MUI indeterminate cycle (ms). */
    private static final int CYCLE_MS = 2100;

    private final Paint track = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint active = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path wave = new Path();

    /** The harness frame: a fixed mid-travel clock so every render is
     * byte-identical (the live clock only runs on a device). */
    private static final long HARNESS_MS = 700L;

    private float fraction;
    private ValueAnimator animator;
    private boolean running;

    /**
     * Every length is pinned to the launcher's density (Ui.dp's
     * scale): the host view is laid out at 1.5 px/dp, and a stroke or
     * amplitude in the device's own density would not fit inside it.
     */
    private final float density = Ui.TARGET_DENSITY;

    public WavyProgress(Context context, int primary, int secondaryContainer) {
        track.setColor(secondaryContainer);
        track.setStyle(Paint.Style.STROKE);
        track.setStrokeWidth(density * STROKE_DP);
        track.setStrokeCap(Paint.Cap.ROUND);
        track.setStrokeJoin(Paint.Join.ROUND);
        active.setColor(primary);
        active.setStyle(Paint.Style.STROKE);
        active.setStrokeWidth(density * STROKE_DP);
        active.setStrokeCap(Paint.Cap.ROUND);
        active.setStrokeJoin(Paint.Join.ROUND);
    }

    /** The progress value; &le; 0.02 renders the indeterminate run. */
    public void setFraction(float value) {
        fraction = Math.max(0f, Math.min(1f, value));
        invalidateSelf();
    }

    /**
     * Keep the drawable animating while it is on screen: one linear clock
     * whose every tick invalidates the host. The harness settles instead.
     */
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
    public int getIntrinsicHeight() {
        return (int) (HEIGHT_DP * density);
    }

    @Override
    public void draw(Canvas canvas) {
        float width = getBounds().width();
        float height = getBounds().height();
        if (width <= 2f) {
            return;
        }
        // The harness renders one settled frame — a fixed clock keeps the
        // snapshot deterministic; on a device the live clock drives the run.
        long now = Motion.seen ? HARNESS_MS : System.currentTimeMillis();
        float mid = height / 2f;

        // The straight track under everything.
        wave.reset();
        wave.moveTo(0f, mid);
        wave.lineTo(width, mid);
        canvas.drawPath(wave, track);
        wave.reset();

        float f = Math.max(0f, Math.min(1f, fraction));
        if (f <= 0.02f) {
            // The MUI two-bar run: each bar's edges slide left0->left1 /
            // right0->right1 over the first 60% of the cycle (CSS
            // ease-in-out), the second bar offset 1150 ms — same numbers
            // as the kit's mui_indeterminate_bar.
            drawRunBar(canvas, now, 0f, -35f, 100f, 100f, -90f);
            drawRunBar(canvas, now, 1150f, -200f, 107f, 107f, -8f);
            return;
        }

        // The wave "starts" at 5%: amplitude ramps 0->full across 5->15%.
        float ramp = Math.max(0f, Math.min(1f, (f - 0.05f) / 0.10f));
        float amp = AMP_DP * density * ramp;
        float lambda = LAMBDA_DP * density;
        float driftCycles = ((now % DRIFT_MS) / (float) DRIFT_MS);

        float x1 = Math.min(width * f, width);
        if (x1 <= 1f) {
            return;
        }
        int steps = Math.max(8, (int) Math.ceil(x1 / 2f));
        float twoPi = (float) (Math.PI * 2.0);
        for (int i = 0; i <= steps; i++) {
            float x = x1 * i / (float) steps;
            float y = mid + amp
                    * (float) Math.sin((x / lambda + driftCycles) * twoPi);
            if (i == 0) {
                wave.moveTo(x, y);
            } else {
                wave.lineTo(x, y);
            }
        }
        canvas.drawPath(wave, active);
    }

    /** One MUI indeterminate bar between eased edge percentages. */
    private void drawRunBar(Canvas canvas, long now, float delayMs,
                            float left0, float right0, float left1, float right1) {
        float t = (((now + delayMs) % CYCLE_MS) / (float) CYCLE_MS);
        t = t >= 0.6f ? 1f : t / 0.6f;
        float e = t < 0.5f ? 2f * t * t : 1f - (-2f * t + 2f) * (-2f * t + 2f) / 2f;
        float left = (left0 + (left1 - left0) * e) / 100f * getBounds().width();
        float right = (right0 + (right1 - right0) * e) / 100f * getBounds().width();
        if (right - left <= 0f) {
            return;
        }
        wave.reset();
        float mid = getBounds().height() / 2f;
        wave.moveTo(Math.max(left, 0f), mid);
        wave.lineTo(Math.min(right, getBounds().width()), mid);
        canvas.drawPath(wave, active);
        wave.reset();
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
        return android.graphics.PixelFormat.TRANSLUCENT;
    }
}
