package android.view;

/** Harness shim: the rounded-corner clip provider (no-op rendering). */
public abstract class ViewOutlineProvider {

    public abstract void getOutline(View view, android.graphics.Outline outline);

    public static final ViewOutlineProvider BACKGROUND = new ViewOutlineProvider() {
        @Override
        public void getOutline(View view, android.graphics.Outline outline) {
        }
    };

    public static final ViewOutlineProvider BOUNDS = new ViewOutlineProvider() {
        @Override
        public void getOutline(View view, android.graphics.Outline outline) {
        }
    };

    public static final ViewOutlineProvider PADDED_BOUNDS = new ViewOutlineProvider() {
        @Override
        public void getOutline(View view, android.graphics.Outline outline) {
        }
    };
}
