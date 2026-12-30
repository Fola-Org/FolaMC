package org.fola.folamc.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.view.View;

import java.util.ArrayList;
import java.util.List;

/**
 * The Home tab's animated shape background — the port of home_bg.rs: 11
 * Material 3 expressive shapes drifting behind the content, slow
 * rotation, phase fade-in first 25% / fade-out last 25%, respawn at a
 * new spot, and the same deterministic xorshift RNG seed so the field
 * looks like the desktop's.
 *
 * It only ticks while it is visible and attached.
 */
public final class HomeBackgroundView extends View {

    private static final int[] PALETTE = {
            0xFF7A5AF8, 0xFFCFC6FF, 0xFF5B5FC7, 0xFFB69CFF, 0xFF9F7AFF,
    };

    private static final String[] SHAPES = {
            "cookie12", "clover4", "sunny", "softburst", "flower",
            "puffy", "ghostish", "cookie9", "boom", "pixelcircle", "clover8",
    };

    /** One drifting shape. */
    private static final class Floater {
        float x;
        float y;
        float size;
        float rotation;
        float rotationSpeed;
        float driftX;
        float driftY;
        float phase;
        float phaseSpeed;
        float peakAlpha;
        int colorIndex;
        String shape;

        float alpha() {
            if (phase < 0.25f) {
                return peakAlpha * (phase / 0.25f);
            }
            if (phase > 0.75f) {
                return peakAlpha * ((1f - phase) / 0.25f);
            }
            return peakAlpha;
        }
    }

    private final List<Floater> floaters = new ArrayList<Floater>();
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path path = new Path();
    private final Runnable tick = new Runnable() {
        @Override
        public void run() {
            long now = System.nanoTime();
            for (Floater f : floaters) {
                float dt = (now - lastNanos) / 1_000_000_000f;
                f.rotation += f.rotationSpeed * dt;
                f.x += f.driftX * dt;
                f.y += f.driftY * dt;
                f.phase += f.phaseSpeed * dt;
                if (f.x < 0.02f) f.x = 0.02f;
                if (f.x > 0.98f) f.x = 0.98f;
                if (f.y < 0.02f) f.y = 0.02f;
                if (f.y > 0.98f) f.y = 0.98f;
                if (f.phase >= 1f) {
                    respawn(f);
                }
            }
            lastNanos = now;
            invalidate();
            if (visible) {
                postOnAnimation(this);
            }
        }
    };
    private long lastNanos;
    private boolean visible;
    private long rng = 0x2A10F3C1L & 0xFFFFL;

    public HomeBackgroundView(Context context) {
        super(context);
        setLayerType(View.LAYER_TYPE_NONE, null);
        for (int i = 0; i < 11; i++) {
            Floater f = new Floater();
            respawn(f);
            f.phase = next() % 1000 / 1000f; // stagger the lifecycles
            floaters.add(f);
        }
    }

    /** The desktop's xorshift (seed^13/^17/^5). */
    private long next() {
        rng ^= (rng << 13) & 0xFFFFFFFFL;
        rng ^= (rng >>> 17);
        rng ^= (rng << 5) & 0xFFFFFFFFL;
        rng &= 0xFFFFFFFFL;
        return rng;
    }

    private float nextF(float low, float high) {
        return low + (Math.abs(next() % 10_000L) / 10_000f) * (high - low);
    }

    private void respawn(Floater f) {
        f.x = nextF(0.04f, 0.96f);
        f.y = nextF(0.04f, 0.96f);
        // Design dp, not raw px: the shapes scale with the rest of the canvas.
        f.size = nextF(56f, 206f) * Ui.dp(getContext(), 1);
        f.rotation = nextF(0f, 360f);
        f.rotationSpeed = nextF(6f, 22f) * (next() % 2 == 0 ? 1f : -1f);
        f.driftX = nextF(0.012f, 0.010f) * (next() % 2 == 0 ? 1f : -1f);
        f.driftY = nextF(0.010f, 0.012f) * (next() % 2 == 0 ? 1f : -1f);
        f.phase = 0f;
        f.phaseSpeed = nextF(0.05f, 0.11f);
        f.peakAlpha = nextF(0.05f, 0.10f);
        f.colorIndex = (int) (Math.abs(next() % PALETTE.length));
        f.shape = SHAPES[(int) (Math.abs(next() % SHAPES.length))];
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        lastNanos = System.nanoTime();
        visible = true;
        postOnAnimation(tick);
    }

    @Override
    protected void onDetachedFromWindow() {
        visible = false;
        removeCallbacks(tick);
        super.onDetachedFromWindow();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        int w = getWidth();
        int h = getHeight();
        for (Floater f : floaters) {
            float alpha = f.alpha();
            if (alpha <= 0.01f) {
                continue;
            }
            paint.setColor(PALETTE[f.colorIndex]);
            paint.setAlpha((int) (alpha * 255f));
            float r = f.size / 2f;
            // A shape's center stays inside [r, w - r]: no floaters
            // bleeding off the edges of the glass.
            float cx = Math.max(r, Math.min(w - r, f.x * w));
            float cy = Math.max(r, Math.min(h - r, f.y * h));
            canvas.save();
            canvas.rotate(f.rotation, cx, cy);
            buildShape(f.shape, cx, cy, r);
            canvas.drawPath(path, paint);
            canvas.restore();
        }
    }

    /** Material 3 expressive shape outlines, as Path geometry. */
    private void buildShape(String kind, float cx, float cy, float r) {
        path.reset();
        if ("clover4".equals(kind) || "clover8".equals(kind)) {
            int lobes = "clover8".equals(kind) ? 8 : 4;
            clover(cx, cy, r, lobes);
        } else if ("sunny".equals(kind)) {
            star(cx, cy, r, 8, 0.45f, true);
        } else if ("softburst".equals(kind) || "boom".equals(kind)) {
            star(cx, cy, r, 12, 0.55f, false);
        } else if ("flower".equals(kind)) {
            clover(cx, cy, r, 5);
        } else if ("puffy".equals(kind) || "ghostish".equals(kind)) {
            blob(cx, cy, r);
        } else if ("pixelcircle".equals(kind)) {
            pixelCircle(cx, cy, r);
        } else {
            // cookie12 / cookie9: the scalloped cookies.
            int sides = "cookie9".equals(kind) ? 9 : 12;
            star(cx, cy, r, sides, 0.88f, false);
        }
    }

    /** n-lobe clover: n circles around the center. */
    private void clover(float cx, float cy, float r, int lobes) {
        float petal = r / (1f + (float) Math.sin(Math.PI / lobes));
        path.addCircle(cx, cy - petal, petal, Path.Direction.CW);
        for (int i = 1; i < lobes; i++) {
            double a = 2 * Math.PI * i / lobes;
            path.addCircle(
                    cx + (float) (Math.sin(a) * petal),
                    cy - (float) (Math.cos(a) * petal),
                    petal, Path.Direction.CW);
        }
    }

    /** Pointed or soft star (inner radius fraction of r). */
    private void star(float cx, float cy, float r, int points, float inner, boolean round) {
        int steps = points * 2;
        for (int i = 0; i <= steps; i++) {
            double a = Math.PI * i / points;
            float rad = (i % 2 == 0) ? r : r * inner;
            float px = (float) (cx + Math.sin(a) * rad);
            float py = (float) (cy - Math.cos(a) * rad);
            if (i == 0) {
                path.moveTo(px, py);
            } else {
                path.lineTo(px, py);
            }
        }
        path.close();
    }

    /** A soft puffy blob: a circle carried over quadratic lifts. */
    private void blob(float cx, float cy, float r) {
        int steps = 10;
        float wobble = r * 0.18f;
        for (int i = 0; i <= steps; i++) {
            double a = 2 * Math.PI * i / steps;
            float lift = (float) (Math.sin(a * 3.0) * wobble);
            float rad = r + lift;
            float px = (float) (cx + Math.cos(a) * rad);
            float py = (float) (cy + Math.sin(a) * rad);
            if (i == 0) {
                path.moveTo(px, py);
            } else {
                path.lineTo(px, py);
            }
        }
        path.close();
    }

    /** A circle drawn from chunky pixels. */
    private void pixelCircle(float cx, float cy, float r) {
        int cells = 6;
        float step = r * 2f / cells;
        for (int gx = 0; gx < cells; gx++) {
            for (int gy = 0; gy < cells; gy++) {
                float px = cx - r + gx * step + step / 2f;
                float py = cy - r + gy * step + step / 2f;
                float dx = (px - cx) / r;
                float dy = (py - cy) / r;
                if (dx * dx + dy * dy <= 1.02f) {
                    path.addRect(px - step / 2f, py - step / 2f,
                            px + step / 2f, py + step / 2f, Path.Direction.CW);
                }
            }
        }
    }
}
