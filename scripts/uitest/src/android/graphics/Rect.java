package android.graphics;

/** Harness shim. */
public class Rect {
    public int left, top, right, bottom;

    public Rect(int l, int t, int r, int b) {
        this.left = l;
        this.top = t;
        this.right = r;
        this.bottom = b;
    }

    public Rect() {
        this(0, 0, 0, 0);
    }

    public Rect(Rect source) {
        this(source.left, source.top, source.right, source.bottom);
    }

    public void set(int l, int t, int r, int b) {
        this.left = l;
        this.top = t;
        this.right = r;
        this.bottom = b;
    }

    public int width() {
        return right - left;
    }

    public int height() {
        return bottom - top;
    }

    public final float centerX() {
        return (left + right) / 2f;
    }

    public final float centerY() {
        return (top + bottom) / 2f;
    }
}
