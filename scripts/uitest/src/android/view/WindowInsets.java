package android.view;

/** Harness shim: the insets dispatch SafeInsets listens to. The harness
 *  window sits inside its frame, so every inset is zero. */
public class WindowInsets {

    public static final class Type {
        public static final int SYSTEM_BARS = 1;
        public static final int DISPLAY_CUTOUT = 2;

        public static int systemBars() {
            return SYSTEM_BARS;
        }

        public static int displayCutout() {
            return DISPLAY_CUTOUT;
        }
    }

    public android.graphics.Insets getInsets(int typeMask) {
        return android.graphics.Insets.NONE;
    }

    public int getSystemWindowInsetLeft() {
        return 0;
    }

    public int getSystemWindowInsetTop() {
        return 0;
    }

    public int getSystemWindowInsetRight() {
        return 0;
    }

    public int getSystemWindowInsetBottom() {
        return 0;
    }

    public DisplayCutout getDisplayCutout() {
        return null;
    }
}
