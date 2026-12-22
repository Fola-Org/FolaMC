package android.view;

import android.content.Context;

/**
 * Harness shim: the game activity's surface slot. Layout behaves like a
 * plain View (the harness lays the tree out the same way); the surface
 * callbacks never fire headless.
 */
public class SurfaceView extends View {

    private final SurfaceHolder holder = new HolderImpl();

    public SurfaceView(Context context) {
        super(context);
    }

    public SurfaceHolder getHolder() {
        return holder;
    }

    private static final class HolderImpl implements SurfaceHolder {
        private Surface surface = new Surface();

        @Override
        public void addCallback(Callback callback) {
        }

        @Override
        public void removeCallback(Callback callback) {
        }

        @Override
        public Surface getSurface() {
            return surface;
        }
    }
}
