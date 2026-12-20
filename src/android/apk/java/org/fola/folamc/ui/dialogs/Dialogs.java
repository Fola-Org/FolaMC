package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.view.Gravity;
import android.view.Window;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.Ui;

/**
 * The one modal frame every launcher dialog mounts inside: the M3
 * expressive modal — a rounded-28 surface card, centered on a dimmed
 * scrim, that pops in with the expressive spatial curve and scales away
 * on dismissal. Plus the shared pill-button factory so no dialog paints
 * the platform Button chrome.
 */
public final class Dialogs {

    private Dialogs() {
    }

    /** Implemented by dialogs so {@link #close} can finish the dismissal. */
    interface Now {
        void dismissNow();
    }

    /**
     * Dress {@code root} as the M3 modal card and center the window on a
     * dimmed scrim. Call inside build(), right after setContentView().
     */
    public static void frame(final Dialog dialog, final LinearLayout root,
                             final Activity activity, int widthDp) {
        FolaTheme.Spec theme = FolaApp.get().theme();
        root.setBackground(Ui.rounded(activity, theme.surfaceHigh, 28));
        int pad = Ui.dp(activity, 22);
        root.setPadding(pad, Ui.dp(activity, 20), pad, Ui.dp(activity, 20));

        Window window = dialog.getWindow();
        if (window != null) {
            int max = activity.getResources().getDisplayMetrics().widthPixels
                    - Ui.dp(activity, 32);
            int width = Math.min(Ui.dp(activity, widthDp), max);
            window.setLayout(width, android.view.ViewGroup.LayoutParams.WRAP_CONTENT);
            window.setGravity(Gravity.CENTER);
            window.setBackgroundDrawable(
                    new android.graphics.drawable.ColorDrawable(android.graphics.Color.TRANSPARENT));
            android.view.WindowManager.LayoutParams lp = window.getAttributes();
            lp.dimAmount = 0.55f;
            lp.width = width;
            window.setAttributes(lp);
            window.setDimAmount(0.55f);
        }

        // The card pops in once the window has laid it out.
        root.post(new Runnable() {
            @Override
            public void run() {
                Motion.popIn(root);
            }
        });
    }

    /** The dismissal: scale/fade the card away, then really dismiss. */
    public static void close(final Dialog dialog) {
        Window window = dialog.getWindow();
        final android.view.View decor = window != null ? window.getDecorView() : null;
        if (decor == null || Boolean.TRUE.equals(decor.getTag())) {
            if (decor == null) {
                dialog.dismiss();
            }
            return;
        }
        decor.setTag(Boolean.TRUE);
        Motion.popOut(decor, new Runnable() {
            @Override
            public void run() {
                if (dialog instanceof Now) {
                    ((Now) dialog).dismissNow();
                } else {
                    dialog.dismiss();
                }
            }
        });
    }

    /** A tonal pill button (the dialogs never paint platform chrome). */
    public static TextView pill(Activity activity, String label,
                                int background, int ink, int radiusDp) {
        return org.fola.folamc.ui.ModeSelectView.pillButton(activity, label, background, ink, radiusDp);
    }

    /** A tonal pill button with a fixed height. */
    public static TextView pill(Activity activity, String label,
                                int background, int ink, int radiusDp, int heightDp) {
        TextView button = pill(activity, label, background, ink, radiusDp);
        button.setMinimumHeight(Ui.dp(activity, heightDp));
        return button;
    }
}
