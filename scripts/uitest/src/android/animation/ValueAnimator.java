package android.animation;

/** Harness shim: a value animator that jumps to the end immediately. */
public final class ValueAnimator extends Animator {

    public interface AnimatorUpdateListener {
        void onAnimationUpdate(ValueAnimator animation);
    }

    private float from;
    private float to;
    private long duration;
    private AnimatorUpdateListener updateListener;
    private AnimatorListener listener;
    private Object animatedValue;
    private Object interpolator;

    public static ValueAnimator ofFloat(float... values) {
        ValueAnimator animator = new ValueAnimator();
        if (values != null && values.length > 0) {
            animator.from = values[0];
            animator.to = values[values.length - 1];
        }
        return animator;
    }

    public static ValueAnimator ofInt(int... values) {
        ValueAnimator animator = new ValueAnimator();
        if (values != null && values.length > 0) {
            animator.from = values[0];
            animator.to = values[values.length - 1];
            animator.intAnimated = true;
        }
        return animator;
    }

    private boolean intAnimated;

    public void setInterpolator(Object interpolator) {
        this.interpolator = interpolator;
    }

    public void addUpdateListener(AnimatorUpdateListener listener) {
        this.updateListener = listener;
    }

    public void addListener(AnimatorListener listener) {
        this.listener = listener;
    }

    public Object getAnimatedValue() {
        return animatedValue;
    }

    @Override
    public void setDuration(long duration) {
        this.duration = duration;
    }

    @Override
    public void start() {
        animatedValue = intAnimated ? Integer.valueOf((int) to) : Float.valueOf(to);
        if (updateListener != null) {
            updateListener.onAnimationUpdate(this);
        }
        if (listener != null) {
            listener.onAnimationStart(this);
            listener.onAnimationEnd(this);
        }
    }

    @Override
    public void cancel() {
    }
}
