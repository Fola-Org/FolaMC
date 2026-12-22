package android.view;

/** Harness shim: the surface + its callbacks, a no-op view tree slot. */
public interface SurfaceHolder {

    interface Callback {
        void surfaceCreated(SurfaceHolder holder);

        void surfaceChanged(SurfaceHolder holder, int format, int width, int height);

        void surfaceDestroyed(SurfaceHolder holder);
    }

    void addCallback(Callback callback);

    void removeCallback(Callback callback);

    Surface getSurface();
}
