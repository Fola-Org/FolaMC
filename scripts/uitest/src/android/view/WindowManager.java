package android.view;

/** Harness shim. */
public final class WindowManager {

    public static class LayoutParams {
        public int width;
        public int height;
        public float dimAmount = -1f;
        public int gravity;
        public int flags;

        public static final int FLAG_DIM_BEHIND = 2;
    }

    private WindowManager() {
    }
}
