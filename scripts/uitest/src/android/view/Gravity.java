package android.view;

/** Harness shim: gravity bit constants. */
public final class Gravity {
    public static final int NO_GRAVITY = 0;
    public static final int CENTER = 17;
    public static final int CENTER_HORIZONTAL = 1;
    public static final int CENTER_VERTICAL = 16;
    public static final int START = 0x00800003;
    public static final int END = 0x00800005;
    public static final int LEFT = 3;
    public static final int RIGHT = 5;
    public static final int TOP = 48;
    public static final int BOTTOM = 80;
    public static final int HORIZONTAL_GRAVITY_MASK = 7;
    public static final int VERTICAL_GRAVITY_MASK = 112;
    public static final int FILL_HORIZONTAL = 7;
    public static final int FILL_VERTICAL = 112;
    public static final int FILL = FILL_HORIZONTAL | FILL_VERTICAL;

    private Gravity() {
    }
}
