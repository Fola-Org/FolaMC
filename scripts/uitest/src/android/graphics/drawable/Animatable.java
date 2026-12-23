package android.graphics.drawable;

/** Harness shim: the framework contract for self-animating drawables. */
public interface Animatable {

    void start();

    void stop();

    boolean isRunning();
}
