package org.fola.folamc.ui;

import android.app.Activity;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.DataHome;
import org.fola.folamc.R;

/**
 * The storage-permission gate: a full-screen card that explains the
 * public FolaMCData data folder (where mods, packs and worlds must be
 * reachable by any file manager), offers the OS grant, and a
 * "continue anyway" that pins the app-storage fallback root instead.
 * MainActivity covers the splash with it until the permission resolves
 * (Launcher.init pins exactly one data root per process).
 */
public final class StorageGateView extends ScrollView {

    /** The gate resolved: {@code dir} is the data root to pin. */
    public interface Resolved {
        void onGateResolved(java.io.File dir, String notice);
    }

    private final Activity activity;
    private DeviceProfile profile;
    private LinearLayout center;
    private LinearLayout card;

    public StorageGateView(final Activity activity, final int requestCode,
                            final Resolved resolved) {
        super(activity);
        this.activity = activity;
        this.profile = DeviceProfile.of(activity.getResources());
        final FolaTheme.Spec theme = FolaApp.get().theme();
        setFillViewport(true);
        setBackgroundColor(theme.background);

        card = Ui.column(activity, theme.surface);
        card.setBackground(Ui.ripple(activity, theme.surface, Ui.R_CARD));
        int pad = Ui.dp(activity, 24);
        card.setPadding(pad, pad, pad, pad);

        ImageView icon = new ImageView(activity);
        icon.setImageResource(R.drawable.ic_folder_open);
        icon.setColorFilter(theme.primary);
        LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 32), Ui.dp(activity, 32));
        iconLp.bottomMargin = Ui.dp(activity, 12);
        card.addView(icon, iconLp);

        TextView title = Ui.text(activity, "FolaMC needs the storage permission", 20,
                theme.onBackground, true);
        card.addView(title, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        TextView body = Ui.text(activity, "FolaMC keeps everything it manages \u2014 accounts, "
                + "Java runtimes, instances, mods, worlds \u2014 in the folder "
                + "FolaMCData at the top of your storage, so you can drop mods, "
                + "resource packs and worlds in with any file manager. "
                + "Android hides that folder from you without this permission.",
                14, theme.onSurfaceVariant, false);
        body.setLineSpacing(Ui.dp(activity, 2), 1f);
        card.addView(body, Ui.margins(Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
                activity, 0, 8, 0, 0));

        TextView path = Ui.pill(activity, DataHome.publicDir().getAbsolutePath(),
                theme.onSecondaryContainer, theme.secondaryContainer);
        Ui.size(path, 12);
        LinearLayout.LayoutParams pathLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        pathLp.topMargin = Ui.dp(activity, 4);
        card.addView(path, pathLp);

        TextView grant = ModeSelectView.pillButton(activity, "Allow storage access",
                theme.primary, theme.onPrimary, Ui.R_CARD);
        LinearLayout.LayoutParams grantLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52));
        grantLp.topMargin = Ui.dp(activity, 20);
        card.addView(grant, grantLp);
        grant.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                DataHome.request(activity, requestCode);
            }
        });

        TextView later = Ui.text(activity, "Continue in app storage instead", 14,
                theme.primary, false);
        LinearLayout.LayoutParams laterLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        laterLp.topMargin = Ui.dp(activity, 16);
        laterLp.gravity = Gravity.CENTER_HORIZONTAL;
        card.addView(later, laterLp);
        later.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                resolved.onGateResolved(DataHome.fallbackDir(activity),
                        "Data is in the app storage folder \u2014 mods and worlds "
                                + "cannot be added with a file manager there. "
                                + "Settings \u25b8 Apps \u25b8 FolaMC \u25b8 Permissions "
                                + "can move it later.");
            }
        });

        center = Ui.column(activity, 0);
        center.setGravity(Gravity.CENTER);
        int margin = Ui.dp(activity, profile.gateMarginDp());
        SafeInsets.pad(center, margin, margin, margin, margin,
                SafeInsets.TOP | SafeInsets.BOTTOM | SafeInsets.SIDES);
        LinearLayout.LayoutParams cardLp = Ui.linear(
                profile.gateCardWidthDp() > 0
                        ? Ui.fitWidthPx(activity, profile.gateCardWidthDp(), 16)
                        : ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT);
        center.addView(card, cardLp);
        addView(center, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    /** Re-flow the gate card width/margins on rotation or window resize. */
    public void applyProfile(DeviceProfile newProfile) {
        if (newProfile == null) {
            return;
        }
        this.profile = newProfile;
        if (center != null) {
            int margin = Ui.dp(activity, profile.gateMarginDp());
            SafeInsets.pad(center, margin, margin, margin, margin,
                    SafeInsets.TOP | SafeInsets.BOTTOM | SafeInsets.SIDES);
        }
        if (card != null) {
            ViewGroup.LayoutParams lp = card.getLayoutParams();
            if (lp instanceof LinearLayout.LayoutParams) {
                lp.width = profile.gateCardWidthDp() > 0
                        ? Ui.fitWidthPx(activity, profile.gateCardWidthDp(), 16)
                        : ViewGroup.LayoutParams.MATCH_PARENT;
                card.setLayoutParams(lp);
            }
        }
    }

    /** Mount helper for the render harness. */
    public static StorageGateView create(Activity activity, int requestCode,
                                         Resolved resolved) {
        return new StorageGateView(activity, requestCode, resolved);
    }
}
