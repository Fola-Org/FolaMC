package org.fola.folamc.ui;

import android.app.Activity;
import android.view.Gravity;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

/**
 * The Gallery / Servers tabs — the desktop's placeholder copy, verbatim,
 * with the desktop's styled empty-state card (rounded 28, icon tile) so
 * the pages read as shipped pages, not stubs. The card block is centered
 * in the viewport and rises in with the expressive stagger.
 */
public final class PlaceholderTab extends ScrollView {

    public static PlaceholderTab create(Activity activity, String title, String body, int icon) {
        return create(activity, DeviceProfile.of(activity.getResources()), title, body, icon);
    }

    public static PlaceholderTab create(Activity activity, DeviceProfile profile,
                                        String title, String body, int icon) {
        return new PlaceholderTab(activity,
                profile != null ? profile : DeviceProfile.of(activity.getResources()),
                title, body, icon);
    }

    private PlaceholderTab(Activity activity, DeviceProfile profile,
                           String title, String body, int icon) {
        super(activity);
        FolaTheme.Spec theme = FolaApp.get().theme();
        setFillViewport(true);
        setBackgroundColor(theme.background);

        LinearLayout content = Ui.column(activity, 0);
        int hpad = Ui.dp(activity, profile.pageSidePaddingDp(24));
        SafeInsets.pad(content, hpad, Ui.dp(activity, 20), hpad, Ui.dp(activity, 24),
                SafeInsets.SIDES | (profile.useNavigationRail() ? SafeInsets.BOTTOM : 0));

        TextView heading = Ui.text(activity, title, 24, theme.onBackground, true);
        content.addView(heading, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        TextView sub = Ui.text(activity, body, 14, theme.onSurfaceVariant, false);
        sub.setLineSpacing(Ui.dp(activity, 2), 1f);
        LinearLayout.LayoutParams subLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(subLp, activity, 0, 4, 0, 0);
        content.addView(sub, subLp);

        // The heading stays at the top of the page (like every other tab);
        // centering heading + card together read as broken layout on a
        // phone — a tall empty band above the title (recorded on device).
        LinearLayout center = new LinearLayout(activity);
        center.setOrientation(LinearLayout.VERTICAL);
        center.addView(content, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));

        // The placeholder card (desktop: MaterialCard rounded 28), centered
        // in the space under the heading.
        LinearLayout cardHolder = new LinearLayout(activity);
        cardHolder.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams holderLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f);
        center.addView(cardHolder, holderLp);

        addView(center, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT));

        // The card is built last so it can sit in the holder (the holder's
        // height resolves once the page is measured).
        LinearLayout card = Ui.column(activity, 0);
        card.setGravity(Gravity.CENTER_HORIZONTAL);
        card.setBackground(Ui.rounded(activity, theme.surface, 28));
        int pad = Ui.dp(activity, 28);
        card.setPadding(pad, pad, pad, pad);

        android.widget.ImageView iconView = new android.widget.ImageView(activity);
        iconView.setImageResource(icon);
        iconView.setColorFilter(theme.onSecondaryContainer);
        android.widget.FrameLayout tile = new android.widget.FrameLayout(activity);
        tile.setBackground(Ui.rounded(activity, theme.secondaryContainer, 22));
        int tilePad = Ui.dp(activity, 20);
        tile.setPadding(tilePad, tilePad, tilePad, tilePad);
        tile.addView(iconView, new android.widget.FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.CENTER));
        card.addView(tile);

        TextView comingSoon = Ui.text(activity,
                "Nothing here yet", 16, theme.onBackground, true);
        comingSoon.setGravity(Gravity.CENTER_HORIZONTAL);
        LinearLayout.LayoutParams soonLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(soonLp, activity, 0, 16, 0, 4);
        card.addView(comingSoon, soonLp);

        TextView hint = Ui.text(activity,
                "This page fills up while you play \u2014 the launcher keeps "
                        + "watching in the background.",
                13, theme.onSurfaceVariant, false);
        hint.setGravity(Gravity.CENTER_HORIZONTAL);
        hint.setLineSpacing(Ui.dp(activity, 2), 1f);
        LinearLayout.LayoutParams hintLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        card.addView(hint, hintLp);

        int cardWidthDp = profile.placeholderCardWidthDp();
        if (profile.widthDp > 0) {
            cardWidthDp = Math.min(cardWidthDp, Math.max(0, profile.widthDp - 48));
        }
        LinearLayout.LayoutParams cardLp = new LinearLayout.LayoutParams(
                Ui.fitWidthPx(activity, cardWidthDp, 24), ViewGroup.LayoutParams.WRAP_CONTENT);
        cardHolder.addView(card, cardLp);

        Motion.stagger(content, 56);
        Motion.stagger(cardHolder, 120);
    }
}
