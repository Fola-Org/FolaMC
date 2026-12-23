package android.graphics;

/** Harness shim. */
public final class PorterDuffColorFilter extends ColorFilter {
    public final int color;
    public final PorterDuff.Mode mode;

    public PorterDuffColorFilter(int color, PorterDuff.Mode mode) {
        this.color = color;
        this.mode = mode;
    }
}
