package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.content.Context;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.SafeInsets;
import org.fola.folamc.ui.Ui;

/**
 * The one modal frame every launcher dialog mounts inside: the M3
 * expressive modal — a rounded-28 surface card, centered on a dimmed
 * scrim, that pops in with the expressive spatial curve and scales away
 * on dismissal. Plus the shared pill-button factory so no dialog paints
 * the platform Button chrome.
 *
 * <p>The card never leaves the window. Its width is clamped to the glass
 * less the system-bar and cutout insets, a scrolling card's height to
 * the same frame, and the rounded root clips its children to its
 * corners — so Export / Cancel / Save stay reachable on a short phone
 * and nothing draws under the status or navigation bar.
 */
public final class Dialogs {

    private Dialogs() {
    }

    /** Implemented by dialogs so {@link #close} can finish the dismissal. */
    interface Now {
        void dismissNow();
    }

    /**
     * A ScrollView that never grows past the visible window less a
     * margin — the card of a scrolling dialog. The window alone cannot
     * be trusted with that bound: on some devices it offers the full
     * display, and the card's last button ends up under the gesture bar.
     */
    public static final class Card extends ScrollView {
        private int maxHeightPx;

        public Card(Context context) {
            super(context);
        }

        @Override
        protected void onMeasure(int widthSpec, int heightSpec) {
            if (maxHeightPx > 0) {
                int mode = MeasureSpec.getMode(heightSpec);
                int size = MeasureSpec.getSize(heightSpec);
                if (mode == MeasureSpec.UNSPECIFIED || size > maxHeightPx) {
                    heightSpec = MeasureSpec.makeMeasureSpec(maxHeightPx,
                            MeasureSpec.AT_MOST);
                }
            }
            super.onMeasure(widthSpec, heightSpec);
        }
    }

    /**
     * The scrolling card of a dialog: setContentView(card(activity,
     * content)). {@link #frame} then dresses the card (not the content)
     * as the rounded surface, so the corners stay put while the content
     * scrolls under them.
     */
    public static ScrollView card(Context context, View content) {
        Card card = new Card(context);
        card.addView(content, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));
        return card;
    }

    /**
     * Dress {@code root}'s card as the M3 modal and center the window on
     * a dimmed scrim. Call inside build(), right after setContentView().
     * When the content sits inside a {@link #card} the card wears the
     * surface and clips to its corners; a dialog without one (the
     * fixed-height version picker) is dressed in place.
     */
    public static void frame(final Dialog dialog, final LinearLayout root,
                             final Activity activity, int widthDp) {
        FolaTheme.Spec theme = FolaApp.get().theme();
        int pad = Ui.dp(activity, 22);
        root.setPadding(pad, Ui.dp(activity, 20), pad, Ui.dp(activity, 20));

        final View card = root.getParent() instanceof Card
                ? (View) root.getParent() : root;
        if (card != root) {
            // The surface belongs to the card; the content scrolls under it.
            root.setBackgroundColor(android.graphics.Color.TRANSPARENT);
        }
        card.setBackground(Ui.rounded(activity, theme.surfaceHigh, 28));
        Ui.clipRounded(card, Ui.dp(activity, 28));

        if (card instanceof Card) {
            // The scrolling card's ceiling: the visible window less a margin.
            ((Card) card).maxHeightPx = Math.max(Ui.dp(activity, 160),
                    SafeInsets.visibleHeightPx(activity) - Ui.dp(activity, 32));
        }

        Window window = dialog.getWindow();
        if (window != null) {
            // Inside the glass, clear of the bars and cutouts on both sides.
            int max = SafeInsets.visibleWidthPx(activity) - Ui.dp(activity, 32);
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
                Motion.popIn(card);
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
