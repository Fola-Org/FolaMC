package android.animation;

/** Harness shim: the animator base with the listener contract. */
public abstract class Animator {

    public interface AnimatorListener {
        void onAnimationStart(Animator animation);

        void onAnimationEnd(Animator animation);

        void onAnimationCancel(Animator animation);

        void onAnimationRepeat(Animator animation);
    }

    public abstract void setDuration(long duration);

    public abstract void start();

    public abstract void cancel();
}
