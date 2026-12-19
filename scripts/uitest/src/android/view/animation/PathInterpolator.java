package android.view.animation;

/** Harness shim: real cubic-bezier math (matches device behavior). */
public class PathInterpolator implements Interpolator {

    private final float x1;
    private final float y1;
    private final float x2;
    private final float y2;

    public PathInterpolator(float x1, float y1, float x2, float y2) {
        this.x1 = x1;
        this.y1 = y1;
        this.x2 = x2;
        this.y2 = y2;
    }

    @Override
    public float getInterpolation(float t) {
        if (t <= 0) {
            return 0;
        }
        if (t >= 1) {
            return 1;
        }
        // Bisection on x, then evaluate y.
        float low = 0;
        float high = 1;
        for (int i = 0; i < 24; i++) {
            float mid = (low + high) / 2f;
            float x = bezier(mid, x1, x2);
            if (x < t) {
                low = mid;
            } else {
                high = mid;
            }
        }
        float mid = (low + high) / 2f;
        return bezier(mid, y1, y2);
    }

    private static float bezier(float t, float a, float b) {
        float oneMinus = 1 - t;
        return 3 * oneMinus * oneMinus * t * a
                + 3 * oneMinus * t * t * b
                + t * t * t;
    }
}
