package android.view;

/**
 * Harness shim: every setter stores nothing and start() is a no-op —
 * Motion.seen renders already applied the end state.
 */
public class ViewPropertyAnimator {
    private final View target;

    ViewPropertyAnimator(View target) {
        this.target = target;
    }

    public ViewPropertyAnimator translationX(float value) {
        target.setTranslationX(value);
        return this;
    }

    public ViewPropertyAnimator translationY(float value) {
        target.setTranslationY(value);
        return this;
    }

    public ViewPropertyAnimator rotation(float degrees) {
        return this;
    }

    public ViewPropertyAnimator alpha(float value) {
        target.setAlpha(value);
        return this;
    }

    public ViewPropertyAnimator scaleX(float value) {
        target.setScaleX(value);
        return this;
    }

    public ViewPropertyAnimator scaleY(float value) {
        target.setScaleY(value);
        return this;
    }

    public ViewPropertyAnimator setDuration(long duration) {
        return this;
    }

    public ViewPropertyAnimator setInterpolator(Object interpolator) {
        return this;
    }

    public ViewPropertyAnimator setStartDelay(long delay) {
        return this;
    }

    public ViewPropertyAnimator withEndAction(Runnable action) {
        if (action != null) {
            action.run();
        }
        return this;
    }

    public void start() {
    }

    public void cancel() {
    }
}
