package org.fola.folamc.ui;

import android.app.Activity;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.R;

/**
 * The splash — the desktop's declarative `startupscreen.xml` rendered
 * through the ported XmlScreen system: the icon slot (the launcher
 * mipmap) pops in with the fast-spatial entrance, the wordmark and
 * caption stagger under it, and the exit morph (`splash.exit`: opacity
 * 1→0, the stage sliding down) is driven through the transition
 * channel — the same file, tokens and timings the desktop runs. The
 * hand-built layout stays as the fallback when the XML cannot be read
 * (the desktop's unwrap_or_default rule).
 */
public final class SplashView extends FrameLayout {

    /** Fired once when the splash is done; the host drops its reference. */
    public interface Listener {
        void onSplashFinished();
    }

    private static final long HOLD_MS = 2600;

    /** The finish callback (the host drops its reference). */
    private final Listener listener;

    /** The declarative screen (null = the fallback layout). */
    private final XmlScreen screen;

    public SplashView(final Activity activity, final Listener listener) {
        super(activity);
        this.listener = listener;
        setBackgroundColor(FolaApp.get().theme().background);

        screen = XmlScreen.parse(activity, R.raw.startupscreen);
        if (screen != null) {
            buildDeclarative(activity);
        } else {
            buildFallback(activity);
        }

        if (Motion.seen) {
            // Harness: snapshot the settled splash, never exit.
            return;
        }
        postDelayed(exitRunnable, HOLD_MS);
    }

    /**
     * startupscreen.xml: splash-icon (the slot) / wordmark / caption in
     * one centered stage, its exit bound to the splash.exit transition.
     */
    private void buildDeclarative(final Activity activity) {
        final ImageView icon = new ImageView(activity);
        icon.setImageResource(R.mipmap.launcher);
        int size = Ui.dp(activity, 96);
        LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(size, size);
        iconLp.gravity = Gravity.CENTER;
        // The desktop's 820ms icon pop, the XML entrance animates the rest.
        icon.setScaleX(0.70f);
        icon.setScaleY(0.70f);
        if (!Motion.seen) {
            icon.animate()
                    .scaleX(1f).scaleY(1f)
                    .setDuration(820)
                    .setInterpolator(Motion.EXPRESSIVE_SPATIAL_FAST)
                    .start();
        } else {
            icon.setScaleX(1f);
            icon.setScaleY(1f);
        }
        screen.slot("icon", icon);
        View rendered = screen.render(activity);
        SafeInsets.pad(rendered, 0, 0, 0, 0,
                SafeInsets.TOP | SafeInsets.BOTTOM | SafeInsets.SIDES);
        addView(rendered, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    /** The hand-built splash (kept as the XML fallback). */
    private void buildFallback(final Activity activity) {
        FrameLayout content = new FrameLayout(activity);
        content.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        SafeInsets.pad(content, 0, 0, 0, 0,
                SafeInsets.TOP | SafeInsets.BOTTOM | SafeInsets.SIDES);

        // The icon pops in dead center; the title + subtitle form one
        // column below it so the hand-off reads top-down.
        final ImageView icon = new ImageView(activity);
        icon.setImageResource(R.mipmap.launcher);
        int size = Ui.dp(activity, 96);
        FrameLayout.LayoutParams iconLp = new FrameLayout.LayoutParams(size, size);
        iconLp.gravity = Gravity.CENTER;
        content.addView(icon, iconLp);
        icon.setScaleX(0.70f);
        icon.setScaleY(0.70f);
        if (!Motion.seen) {
            icon.animate()
                    .scaleX(1f).scaleY(1f)
                    .setDuration(820)
                    .setInterpolator(Motion.EXPRESSIVE_SPATIAL_FAST)
                    .start();
        } else {
            icon.setScaleX(1f);
            icon.setScaleY(1f);
        }

        LinearLayout wordmark = Ui.column(activity, 0);
        wordmark.setGravity(Gravity.CENTER_HORIZONTAL);

        TextView title = Ui.text(activity, "FolaMC", 28, FolaApp.get().theme().onBackground, true);
        title.setGravity(Gravity.CENTER_HORIZONTAL);
        TextView subtitle = Ui.text(activity, "The Material You Minecraft launcher",
                14, FolaApp.get().theme().onSurfaceVariant, false);
        subtitle.setGravity(Gravity.CENTER_HORIZONTAL);
        LinearLayout.LayoutParams titleLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        titleLp.gravity = Gravity.CENTER_HORIZONTAL;
        LinearLayout.LayoutParams subLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        subLp.gravity = Gravity.CENTER_HORIZONTAL;
        subLp.topMargin = Ui.dp(activity, 4);
        wordmark.addView(title, titleLp);
        wordmark.addView(subtitle, subLp);

        FrameLayout.LayoutParams wordmarkLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        wordmarkLp.gravity = Gravity.CENTER_HORIZONTAL | Gravity.CENTER_VERTICAL;
        wordmarkLp.topMargin = Ui.dp(activity, 96);
        content.addView(wordmark, wordmarkLp);

        // Content rises with the expressive spatial curve (960ms).
        Motion.riseIn(wordmark, 1150);

        addView(content, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    /**
     * The storage gate covered the splash while the permission resolved:
     * re-arm the hold timer so the reveal gets its full screen time
     * (the desktop's hand-off stays continuous).
     */
    public void resetHold() {
        removeCallbacks(exitRunnable);
        if (!Motion.seen) {
            postDelayed(exitRunnable, HOLD_MS);
        }
    }

    private final Runnable exitRunnable = new Runnable() {
        @Override
        public void run() {
            exit();
        }
    };

    /** The cover lifts away, then the host drops the reference. */
    private void exit() {
        if (screen != null) {
            // The declarative exit: drive splash.exit (opacity 1→0, the
            // stage sliding down 640dp) through the transition channel.
            final long duration = 350;
            final android.view.animation.Interpolator curve =
                    Motion.EXPRESSIVE_SPATIAL_FAST;
            if (Motion.seen) {
                screen.set("splash.exit", 1f);
                finishExit();
                return;
            }
            android.animation.ValueAnimator animator =
                    android.animation.ValueAnimator.ofFloat(0f, 1f);
            animator.setDuration(duration);
            animator.setInterpolator(curve);
            animator.addUpdateListener(new android.animation.ValueAnimator.AnimatorUpdateListener() {
                @Override
                public void onAnimationUpdate(android.animation.ValueAnimator animation) {
                    screen.set("splash.exit",
                            (Float) animation.getAnimatedValue());
                }
            });
            animator.addListener(new android.animation.Animator.AnimatorListener() {
                @Override
                public void onAnimationStart(android.animation.Animator a) {
                }

                @Override
                public void onAnimationRepeat(android.animation.Animator a) {
                }

                @Override
                public void onAnimationCancel(android.animation.Animator a) {
                }

                @Override
                public void onAnimationEnd(android.animation.Animator a) {
                    finishExit();
                }
            });
            animator.start();
            return;
        }
        animate()
                .alpha(0f)
                .scaleX(1.06f).scaleY(1.06f)
                .setDuration(Motion.T_SPATIAL_SLOW)
                .setInterpolator(Motion.EXPRESSIVE_SPATIAL_SLOW)
                .withEndAction(new Runnable() {
                    @Override
                    public void run() {
                        finishExit();
                    }
                })
                .start();
    }

    private void finishExit() {
        if (getParent() instanceof ViewGroup) {
            ((ViewGroup) getParent()).removeView(SplashView.this);
        }
        listener.onSplashFinished();
    }
}
