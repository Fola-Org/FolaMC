package android.view.animation;

/** Harness shim: compile-compatible animation base (never runs). */
public abstract class Animation {
    public static final int RELATIVE_TO_SELF = 1;
    public static final int RELATIVE_TO_PARENT = 2;
    public static final int ABSOLUTE = 0;

    public void setDuration(long duration) {
    }

    public void setInterpolator(Interpolator interpolator) {
    }

    public void setStartOffset(long offset) {
    }

    public void setFillAfter(boolean after) {
    }

    public void start() {
    }

    public void cancel() {
    }
}
