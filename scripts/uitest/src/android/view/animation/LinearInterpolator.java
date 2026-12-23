package android.view.animation;

/** Harness shim: the constant-rate interpolator. */
public class LinearInterpolator implements Interpolator {

    @Override
    public float getInterpolation(float input) {
        return input;
    }
}
