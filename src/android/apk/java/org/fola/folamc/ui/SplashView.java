package org.fola.folamc.ui;

import android.app.Activity;
import android.view.Gravity;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.R;

/**
 * The splash: the launcher icon pops in (the desktop's 820ms spring),
 * the content rises under it, then — after ~3.2s — the whole cover
 * scales up and fades away with the expressive slow-spatial curve so
 * the login screen reads as one continuous reveal (the desktop's
 * morphing hand-off).
 */
public final class SplashView extends FrameLayout {

    /** Fired once when the splash is done; the host drops its reference. */
    public interface Listener {
        void onSplashFinished();
    }

    private static final long HOLD_MS = 2600;

    /** The finish callback (the host drops its reference). */
    private final Listener listener;

    public SplashView(final Activity activity, final Listener listener) {
        super(activity);
        this.listener = listener;
        setBackgroundColor(FolaApp.get().theme().background);

        FrameLayout content = new FrameLayout(activity);
        content.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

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

        if (Motion.seen) {
            // Harness: snapshot the settled splash, never exit.
            return;
        }
        postDelayed(exitRunnable, HOLD_MS);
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
        animate()
                .alpha(0f)
                .scaleX(1.06f).scaleY(1.06f)
                .setDuration(Motion.T_SPATIAL_SLOW)
                .setInterpolator(Motion.EXPRESSIVE_SPATIAL_SLOW)
                .withEndAction(new Runnable() {
                    @Override
                    public void run() {
                        if (getParent() instanceof ViewGroup) {
                            ((ViewGroup) getParent()).removeView(SplashView.this);
                        }
                        listener.onSplashFinished();
                    }
                })
                .start();
    }
}
