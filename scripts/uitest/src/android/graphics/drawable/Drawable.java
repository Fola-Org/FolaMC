package android.graphics.drawable;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffColorFilter;

/** Harness shim: base drawable with the subset the launcher uses. */
public abstract class Drawable {

    private PorterDuffColorFilter filter;
    private android.graphics.Rect bounds = new android.graphics.Rect(0, 0, 0, 0);

    public abstract void draw(Canvas canvas);

    public void setColorFilter(ColorFilter filter) {
        // The framework form (the PorterDuff-specific callers pass a
        // PorterDuffColorFilter, which is-a ColorFilter).
        this.filter = filter instanceof PorterDuffColorFilter
                ? (PorterDuffColorFilter) filter : null;
    }

    public void setColorFilter(int color, PorterDuff.Mode mode) {
        this.filter = new PorterDuffColorFilter(color, mode);
    }

    public PorterDuffColorFilter getColorFilter() {
        return filter;
    }

    public void setBounds(int l, int t, int r, int b) {
        bounds = new android.graphics.Rect(l, t, r, b);
    }

    public void setBounds(android.graphics.Rect rect) {
        bounds = new android.graphics.Rect(rect);
    }

    public android.graphics.Rect getBounds() {
        return bounds;
    }

    public int getIntrinsicWidth() {
        return -1;
    }

    public int getIntrinsicHeight() {
        return -1;
    }

    public Drawable mutate() {
        return this;
    }

    public boolean isStateful() {
        return false;
    }

    public boolean setState(int[] state) {
        return false;
    }

    public int[] getState() {
        return new int[0];
    }

    public void jumpToCurrentState() {
    }

    public void setCallback(Object callback) {
    }

    public void setAlpha(int alpha) {
    }

    public void invalidateSelf() {
        // The harness snapshots on demand; nothing to invalidate.
    }

    public int getOpacity() {
        return android.graphics.PixelFormat.TRANSLUCENT;
    }
}
