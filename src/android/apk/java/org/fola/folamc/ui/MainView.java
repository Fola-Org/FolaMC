package org.fola.folamc.ui;

import android.app.Activity;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.PopupWindow;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.dialogs.AddAccountDialog;
import org.fola.folamc.ui.dialogs.CreateInstanceDialog;
import org.fola.folamc.ui.dialogs.JavaPickerDialog;
import org.fola.folamc.ui.dialogs.PreparingDialog;
import org.fola.folamc.ui.settings.SettingsLayer;
import org.json.JSONArray;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;

/**
 * The launcher shell — the topbar + the five-tab content + the adaptive
 * navigation, the Android body of the desktop's JavaClient view.
 *
 * Size by device: phones get a Material bottom navigation bar (thumb
 * reach beats width on a 5-inch glass) with the create-instance FAB
 * above it; tablets get the desktop's collapsed navigation rail on the
 * left. The Settings page opens as a fullscreen layer over the shell,
 * exactly like the desktop's fullscreen settings.
 *
 * Motion: tab switches slide on the shared axis following the nav delta,
 * the bottom bar morphs the active indicator pill between items, the FAB
 * springs in, and every touch target leans into the press (M3 expressive).
 */
public final class MainView extends FrameLayout {

    /** A destination in the shell. */
    private static final class Destination {
        final String value;
        final String label;
        final int icon;

        Destination(String value, String label, int icon) {
            this.value = value;
            this.label = label;
            this.icon = icon;
        }
    }

    // The destinations (the rail keeps all six — the desktop's side
    // menu order). The PHONE bottom bar carries only the first four
    // plus a "More" item that opens a bottom sheet with Gallery and
    // Servers: M3 navigation bars hold 3-5 destinations, and six
    // squeezed ~60dp each — narrower than the "Instances" label.
    private static final Destination[] DESTINATIONS = {
            new Destination("home", "Home", R.drawable.ic_home),
            new Destination("instances", "Instances", R.drawable.ic_folder),
            new Destination("discover", "Discover", R.drawable.ic_explore),
            new Destination("skins", "Skins", R.drawable.ic_checkroom),
            new Destination("gallery", "Gallery", R.drawable.ic_photo_library),
            new Destination("servers", "Servers", R.drawable.ic_dns),
    };

    /** How many destinations the phone bottom bar shows before More. */
    private static final int BAR_DESTINATIONS = 4;

    /** The bar's More slot (tag_nav_index) — opens the bottom sheet. */
    private static final int MORE_SLOT = BAR_DESTINATIONS;

    private final Activity activity;
    private DeviceProfile profile;

    private LinearLayout shell;
    private FrameLayout contentFrame;
    private LinearLayout topbar;
    private LinearLayout navBar;      // phone bottom bar
    private LinearLayout rail;        // tablet left rail
    private int selected = -1;

    // Tabs (built lazily, kept for state).
    private HomeTab homeTab;
    private InstancesTab instancesTab;
    private DiscoverTab discoverTab;
    private SkinsTab skinsTab;
    private View galleryTab;
    private View serversTab;

    private SettingsLayer settingsLayer;
    private boolean settingsOpen;
    private ModPageView modPageLayer;
    private boolean modPageOpen;
    private View consoleFullscreenLayer;
    private boolean consoleFullscreenOpen;
    private TextView shellNotice;

    public MainView(Activity activity, DeviceProfile profile) {
        super(activity);
        this.activity = activity;
        this.profile = profile != null ? profile : DeviceProfile.of(activity.getResources());
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        rebuild();
    }

    /** Re-flow the whole shell (config change: rotation, fold, resize). */
    public void applyProfile(DeviceProfile newProfile) {
        if (newProfile == null) {
            return;
        }
        hideAccountMenu();
        hideMoreSheet();
        this.profile = newProfile;
        int keep = selected;
        if (homeTab != null) {
            homeTab.applyProfile(newProfile);
        }
        if (instancesTab != null) {
            instancesTab.applyProfile(newProfile);
        }
        if (discoverTab != null) {
            discoverTab.applyProfile(newProfile);
        }
        if (skinsTab != null) {
            skinsTab.applyProfile(newProfile);
        }
        if (settingsLayer != null) {
            settingsLayer.applyProfile(newProfile);
        }
        if (modPageLayer != null) {
            modPageLayer.applyProfile(newProfile);
        }
        rebuild();
        if (keep >= 0) {
            setSelected(keep, false);
        }
        restoreOverlays();
    }

    /** Re-attach the overlays that stayed open across the shell rebuild. */
    private void restoreOverlays() {
        // Low to high, mirroring onBack()'s priority: console > mod page > settings.
        if (settingsOpen && settingsLayer != null) {
            attachLayer(settingsLayer);
        }
        if (modPageOpen && modPageLayer != null) {
            attachLayer(modPageLayer);
        }
        if (consoleFullscreenOpen) {
            consoleFullscreenLayer = null;
            if (instancesTab != null && instancesTab.getViewDetails() != null) {
                consoleFullscreenLayer =
                        instancesTab.getViewDetails().buildConsoleFullscreen();
            }
            if (consoleFullscreenLayer != null) {
                attachLayer(consoleFullscreenLayer);
            } else {
                // The details view went away with the old shell: do not
                // leave a phantom fullscreen layer eating the next Back.
                consoleFullscreenOpen = false;
            }
        }
        if (shellNotice != null && shellNotice.getVisibility() == VISIBLE) {
            shellNotice.bringToFront();
        }
    }

    private void attachLayer(View layer) {
        if (layer == null) {
            return;
        }
        ViewGroup parent = layer.getParent() instanceof ViewGroup
                ? (ViewGroup) layer.getParent() : null;
        if (parent != null) {
            parent.removeView(layer);
        }
        addView(layer, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        layer.bringToFront();
    }

    private void rebuild() {
        FolaTheme.Spec theme = FolaApp.get().theme();
        // Detach the active tab from the old content pane before the old
        // shell leaves; the cached tab is re-added to the new pane below.
        if (contentFrame != null) {
            contentFrame.removeAllViews();
        }
        removeAllViews();
        setBackgroundColor(theme.background);

        shell = new LinearLayout(activity);
        shell.setOrientation(LinearLayout.HORIZONTAL);
        addView(shell, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        // The rail replaces the bottom bar on tablets.
        if (profile.useNavigationRail()) {
            rail = buildRail(theme);
            shell.addView(rail, new LinearLayout.LayoutParams(
                    Ui.dp(activity, profile.navigationRailWidthDp()),
                    ViewGroup.LayoutParams.MATCH_PARENT));
            navBar = null;
        } else {
            rail = null;
            navBar = buildBottomBar(theme);
        }

        LinearLayout mainColumn = Ui.column(activity, 0);
        shell.addView(mainColumn, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.MATCH_PARENT, 1f));

        topbar = buildTopbar(theme);
        mainColumn.addView(topbar, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                Ui.dp(activity, profile.topbarHeightDp())));

        contentFrame = new FrameLayout(activity);
        mainColumn.addView(contentFrame, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        if (navBar != null) {
            mainColumn.addView(navBar, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 80)));
        }
        if (shellNotice != null) {
            addView(shellNotice, noticeLayoutParams());
        }
    }

    // ----------------------------------------------------------------
    // Top bar

    private LinearLayout buildTopbar(FolaTheme.Spec theme) {
        LinearLayout bar = Ui.row(activity, theme.surfaceLow);
        int hpad = Ui.dp(activity, profile.topbarHorizontalPaddingDp());
        bar.setPadding(hpad, Ui.dp(activity, 4), hpad, Ui.dp(activity, 4));

        ImageView icon = new ImageView(activity);
        icon.setImageResource(R.mipmap.launcher);
        icon.setColorFilter(theme.onBackground);
        LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 26), Ui.dp(activity, 26));
        iconLp.rightMargin = Ui.dp(activity, 10);
        bar.addView(icon, iconLp);

        TextView title = Ui.text(activity, "FolaMC", 18, theme.onBackground, true);
        title.setSingleLine(true);
        bar.addView(title, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        TextView enginePill = Ui.pill(activity, "Java", theme.onSecondaryContainer,
                theme.secondaryContainer);
        LinearLayout.LayoutParams pillLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        pillLp.leftMargin = Ui.dp(activity, 8);
        bar.addView(enginePill, pillLp);

        if (profile.useNavigationRail()) {
            TextView version = Ui.text(activity, "v" + launcherVersion(),
                    12, theme.onSurfaceFaint, false);
            version.setSingleLine(true);
            LinearLayout.LayoutParams versionLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            versionLp.leftMargin = Ui.dp(activity, 8);
            bar.addView(version, versionLp);
        }

        // Spring the account chip + actions to the right.
        View spring = new View(activity);
        bar.addView(spring, new LinearLayout.LayoutParams(0, 1, 1f));

        final LinearLayout accountChip = buildAccountChip(theme);
        LinearLayout.LayoutParams chipLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 40));
        bar.addView(accountChip, chipLp);
        accountChip.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showAccountMenu(accountChip);
            }
        });
        Motion.press(accountChip);

        // The engine switch rides the topbar like the desktop's
        // "Move to Rust" pill (the swap arrows + the label) — a wide rail
        // layout carries the text, a 360dp phone keeps the icon-only
        // button so the bar never overflows.
        if (profile.useNavigationRail()) {
            TextView moveBtn = Ui.pill(activity, "Move to Rust",
                    theme.onSecondaryContainer, theme.secondaryContainer);
            moveBtn.setCompoundDrawablesRelativeWithIntrinsicBounds(
                    R.drawable.ic_swap_horiz, 0, 0, 0);
            moveBtn.setCompoundDrawablePadding(Ui.dp(activity, 6));
            LinearLayout.LayoutParams moveLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 40));
            moveLp.leftMargin = Ui.dp(activity, 8);
            bar.addView(moveBtn, moveLp);
            moveBtn.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    if (host() != null) {
                        host().showModeSelect();
                    }
                }
            });
            Motion.press(moveBtn);
        } else {
            bar.addView(Ui.iconButton(activity, R.drawable.ic_swap_horiz,
                    theme.onSurfaceVariant, "Move to Rust", new View.OnClickListener() {
                        @Override
                        public void onClick(View v) {
                            if (host() != null) {
                                host().showModeSelect();
                            }
                        }
                    }), new LinearLayout.LayoutParams(
                    Ui.dp(activity, 44), Ui.dp(activity, 44)));
        }

        bar.addView(Ui.iconButton(activity, R.drawable.ic_settings, theme.onSurfaceVariant,
                "Settings", new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        openSettings(SettingsLayer.SECTION_PICKER);
                    }
                }), new LinearLayout.LayoutParams(
                Ui.dp(activity, 44), Ui.dp(activity, 44)));

        // Logout — the desktop's last topbar action: sign out and fall
        // back to the login screen (the account menu's Logout handler).
        bar.addView(Ui.iconButton(activity, R.drawable.ic_logout, theme.onSurfaceVariant,
                "Logout", new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        onAccountMenu(3);
                    }
                }), new LinearLayout.LayoutParams(
                Ui.dp(activity, 44), Ui.dp(activity, 44)));

        return bar;
    }

    /** username + status dot + status label — the desktop account chip. */
    private LinearLayout buildAccountChip(FolaTheme.Spec theme) {
        boolean wide = profile.useNavigationRail();
        LinearLayout chip = Ui.row(activity);
        chip.setBackground(Ui.ripple(activity, theme.surfaceHighest, Ui.dp(activity, 20)));
        int hp = Ui.dp(activity, 12);
        int vp = Ui.dp(activity, 4);
        chip.setPadding(hp, vp, hp, vp);

        // The wide (rail) layouts wear the desktop's full composite pill —
        // name, the dot + status sub-label and the avatar glyph. A 360dp
        // phone drops the status text and the avatar (the old chip used to
        // print "Not signed in" twice and overflow the bar); the status
        // view stays in the tree because the account refresh writes to it.
        TextView name = Ui.text(activity, "Not signed in", 13, theme.onBackground, true);
        name.setSingleLine(true);
        name.setEllipsize(android.text.TextUtils.TruncateAt.END);
        name.setMaxWidth(Ui.dp(activity, wide ? 96 : 72));
        LinearLayout.LayoutParams nameLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        nameLp.weight = 0f;
        chip.addView(name, nameLp);

        View dot = new View(activity);
        dot.setBackground(Ui.dot(activity, FolaTheme.STATUS_OFFLINE, Ui.dp(activity, 8)));
        LinearLayout.LayoutParams dotLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 8), Ui.dp(activity, 8));
        dotLp.leftMargin = Ui.dp(activity, 8);
        dotLp.gravity = Gravity.CENTER_VERTICAL;
        chip.addView(dot, dotLp);

        TextView status = Ui.text(activity, "", 12, theme.onSurfaceVariant, false);
        if (wide) {
            LinearLayout.LayoutParams statusLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT);
            statusLp.leftMargin = Ui.dp(activity, 2);
            chip.addView(status, statusLp);
        } else {
            status.setVisibility(View.GONE);
            chip.addView(status, new LinearLayout.LayoutParams(0, 0));
        }

        if (wide) {
            ImageView avatar = new ImageView(activity);
            avatar.setImageResource(R.drawable.ic_account_circle);
            avatar.setColorFilter(theme.onSurfaceVariant);
            LinearLayout.LayoutParams avatarLp = new LinearLayout.LayoutParams(
                    Ui.dp(activity, 22), Ui.dp(activity, 22));
            avatarLp.leftMargin = Ui.dp(activity, 6);
            avatarLp.gravity = Gravity.CENTER_VERTICAL;
            chip.addView(avatar, avatarLp);
        }

        chip.setTag(R.id.tag_account_name, name);
        chip.setTag(R.id.tag_account_dot, dot);
        chip.setTag(R.id.tag_account_status, status);
        refreshAccountChip();
        return chip;
    }

    private void refreshAccountChip() {
        FolaApp.get().loadAccounts(new FolaApp.Ui<Boolean>() {
            @Override
            public void onUi(Boolean ok) {
                if (topbar == null) {
                    return;
                }
                LinearLayout chip = findAccountChip();
                if (chip == null) {
                    return;
                }
                JSONObject accounts = FolaApp.get().accounts();
                // org.json's optString() only returns the fallback for a
                // *missing* key. The Rust bridge emits `"username": null`
                // when nobody is signed in, and JSONObject.NULL.toString()
                // is the literal string "null" — so the fallback never fired
                // and the chip rendered "null • Not signed in".
                String username = textOr(accounts, "username", "Not signed in");
                String status = textOr(accounts, "status", "Not signed in");
                String dot = textOr(accounts, "status_dot", "#9CA3AF");

                TextView name = (TextView) chip.getTag(R.id.tag_account_name);
                TextView statusView = (TextView) chip.getTag(R.id.tag_account_status);
                View dotView = (View) chip.getTag(R.id.tag_account_dot);
                name.setText(username);
                statusView.setText(status);
                try {
                    dotView.getBackground().setColorFilter(
                            new android.graphics.PorterDuffColorFilter(
                                    FolaTheme.parseHex(dot, FolaTheme.STATUS_OFFLINE),
                                    android.graphics.PorterDuff.Mode.SRC_ATOP));
                } catch (Exception ignored) {
                    // keep the old dot
                }
            }
        });
    }

    /**
     * optString() that treats JSON null (and blank values) as absent.
     * JSONObject.NULL is a sentinel whose toString() is "null", so the
     * plain optString(key, fallback) never falls back for a null field.
     */
    private static String textOr(JSONObject object, String key, String fallback) {
        if (object == null || !object.has(key) || object.isNull(key)) {
            return fallback;
        }
        String value = object.optString(key, fallback);
        return (value == null || value.trim().isEmpty()) ? fallback : value;
    }

    private LinearLayout findAccountChip() {
        if (topbar == null) {
            return null;
        }
        for (int i = 0; i < topbar.getChildCount(); i++) {
            View child = topbar.getChildAt(i);
            if (child instanceof LinearLayout && child.getTag(R.id.tag_account_name) != null) {
                return (LinearLayout) child;
            }
        }
        return null;
    }

    /** The account dropdown — profile, add, refresh, logout (desktop order). */
    private void showAccountMenu(View anchor) {
        final JSONObject accounts = FolaApp.get().accounts();
        final String kind = accounts.optString("kind", "No active session");

        List<String> labels = new ArrayList<String>();
        labels.add(accounts.optString("username", "Not signed in"));
        labels.add("Add new account");
        labels.add("Update profile");
        labels.add("Logout");

        LinearLayout menu = Ui.column(activity, 0);
        menu.setBackground(Ui.rounded(activity, FolaApp.get().theme().surfaceHigh, Ui.R_CARD));
        int pad = Ui.dp(activity, 8);
        menu.setPadding(pad, pad, pad, pad);

        String[] subs = {kind, "Add a Microsoft, Ely.By or offline account",
                "Refreshes your Microsoft token", "Back to the login screen"};
        for (int i = 0; i < labels.size(); i++) {
            final int index = i;
            LinearLayout row = Ui.row(activity);
            row.setPadding(pad, pad, pad, pad);
            row.setBackground(Ui.ripple(activity, FolaApp.get().theme().surfaceHigh, Ui.R_ROW));

            LinearLayout texts = Ui.column(activity, 0);
            texts.addView(Ui.text(activity, labels.get(i), 14,
                    FolaApp.get().theme().onBackground, true));
            texts.addView(Ui.text(activity, subs[i], 12,
                    FolaApp.get().theme().onSurfaceVariant, false));
            row.addView(texts, new LinearLayout.LayoutParams(0,
                    ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            row.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    hideAccountMenu();
                    onAccountMenu(index);
                }
            });
            menu.addView(row, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        int[] pos = new int[2];
        anchor.getLocationInWindow(pos);
        int width = Ui.dp(activity, profile.accountMenuWidthDp());
        PopupWindow popup = new PopupWindow(menu, width, ViewGroup.LayoutParams.WRAP_CONTENT, true);
        popup.setBackgroundDrawable(Ui.rounded(activity,
                FolaApp.get().theme().surfaceHigh, Ui.R_CARD));
        popup.setOutsideTouchable(true);
        popup.showAtLocation(this, Gravity.TOP | Gravity.END,
                Ui.dp(activity, profile.popupMarginDp()),
                pos[1] + anchor.getHeight() + Ui.dp(activity, 8));
        if (!Motion.seen) {
            Motion.springIn(menu);
        }
        accountMenu = popup;
    }

    private PopupWindow accountMenu;

    private void hideAccountMenu() {
        if (accountMenu != null) {
            accountMenu.dismiss();
            accountMenu = null;
        }
    }

    // ----------------------------------------------------------------
    // The More sheet (the phone bar's fifth slot) — Gallery and Servers
    // in an M3 modal bottom sheet: scrim + rounded-top surface + drag
    // handle, one row per destination.

    private FrameLayout moreSheetLayer;
    private boolean moreSheetOpen;

    private void showMoreSheet() {
        hideAccountMenu();
        hideMoreSheet();
        final FolaTheme.Spec theme = FolaApp.get().theme();

        final FrameLayout layer = new FrameLayout(activity);
        layer.setBackgroundColor(theme.scrim);
        layer.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                hideMoreSheet();
            }
        });

        LinearLayout sheet = Ui.column(activity, theme.surfaceLow);
        sheet.setBackground(Ui.roundedCorners(activity, theme.surfaceLow, 28, 28, 0, 0));
        int hpad = Ui.dp(activity, 8);
        sheet.setPadding(hpad, Ui.dp(activity, 12), hpad, Ui.dp(activity, 20));

        // The M3 drag handle.
        View handle = new View(activity);
        int handleColor = (theme.onSurfaceVariant & 0x00FFFFFF) | 0x66000000;
        handle.setBackground(Ui.rounded(activity, handleColor, 2));
        LinearLayout.LayoutParams handleLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 32), Ui.dp(activity, 4));
        handleLp.gravity = Gravity.CENTER_HORIZONTAL;
        handleLp.bottomMargin = Ui.dp(activity, 12);
        sheet.addView(handle, handleLp);

        sheet.addView(sheetRow(theme, "Gallery",
                "Screenshots and clips from your instances",
                R.drawable.ic_photo_library, 4));
        sheet.addView(sheetRow(theme, "Servers",
                "Saved multiplayer servers",
                R.drawable.ic_dns, 5));

        layer.addView(sheet, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM));

        addView(layer, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        layer.bringToFront();
        Motion.springIn(sheet);
        moreSheetLayer = layer;
        moreSheetOpen = true;
    }

    /** One sheet destination row: icon, title, supporting text. */
    private LinearLayout sheetRow(FolaTheme.Spec theme, String title,
                                  String supporting, int iconRes, final int dest) {
        LinearLayout row = Ui.row(activity);
        int pad = Ui.dp(activity, 16);
        row.setPadding(pad, pad, pad, pad);
        row.setBackground(Ui.ripple(activity, theme.surfaceLow, Ui.R_ROW));
        row.setMinimumHeight(Ui.dp(activity, 56));

        ImageView icon = new ImageView(activity);
        icon.setImageResource(iconRes);
        icon.setColorFilter(theme.onSecondaryContainer);
        LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 24), Ui.dp(activity, 24));
        iconLp.rightMargin = Ui.dp(activity, 16);
        row.addView(icon, iconLp);

        LinearLayout texts = Ui.column(activity, 0);
        texts.addView(Ui.text(activity, title, 16, theme.onBackground, true));
        texts.addView(Ui.text(activity, supporting, 13, theme.onSurfaceVariant, false));
        row.addView(texts, new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        row.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                hideMoreSheet();
                setSelected(dest, true);
            }
        });
        Motion.press(row);
        return row;
    }

    private void hideMoreSheet() {
        moreSheetOpen = false;
        final FrameLayout layer = moreSheetLayer;
        if (layer != null) {
            moreSheetLayer = null;
            Motion.fadeOut(layer, new Runnable() {
                @Override
                public void run() {
                    if (!moreSheetOpen && layer.getParent() == MainView.this) {
                        removeView(layer);
                    }
                }
            });
        }
    }

    private void onAccountMenu(int index) {
        if (index == 0 || index == 1) {
            openSettings(SettingsLayer.SECTION_ACCOUNT);
        } else if (index == 2) {
            FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                @Override
                public String run() {
                    return Launcher.sessionRefresh();
                }
            }, new FolaApp.Ui<String>() {
                @Override
                public void onUi(String raw) {
                    refreshAccountChip();
                }
            });
        } else {
            FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                @Override
                public String run() {
                    return Launcher.accountSignOut();
                }
            }, new FolaApp.Ui<String>() {
                @Override
                public void onUi(String raw) {
                    if (host() != null) {
                        host().showLogin();
                    }
                }
            });
        }
    }

    // ----------------------------------------------------------------
    // Navigation

    /**
     * One nav destination: a 64x32dp active indicator pill behind the
     * icon (the M3 bottom-navigation treatment), the 24dp glyph and the
     * 12sp label. The pill morphs in when the item becomes active.
     */
    private LinearLayout buildNavItem(FolaTheme.Spec theme,
                                      final Destination dest, final int index) {
        final LinearLayout item = Ui.column(activity, 0);
        item.setGravity(Gravity.CENTER_HORIZONTAL);
        // No side padding: the label needs every dp of the ~60dp a phone
        // gives each of the six destinations.
        item.setPadding(0, Ui.dp(activity, 8), 0, Ui.dp(activity, 4));

        FrameLayout iconWrap = new FrameLayout(activity);
        LinearLayout.LayoutParams iconWrapLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 32));
        iconWrapLp.gravity = Gravity.CENTER_HORIZONTAL;

        final View pill = new View(activity);
        pill.setBackground(Ui.rounded(activity, theme.secondaryContainer, Ui.dp(activity, 16)));
        // Centre a 64dp pill rather than stretching it across the whole item.
        iconWrap.addView(pill, new FrameLayout.LayoutParams(
                Ui.dp(activity, 64), ViewGroup.LayoutParams.MATCH_PARENT, Gravity.CENTER));

        final ImageView icon = new ImageView(activity);
        icon.setImageResource(dest.icon);
        FrameLayout.LayoutParams iconLp = new FrameLayout.LayoutParams(
                Ui.dp(activity, 24), Ui.dp(activity, 24));
        iconLp.gravity = Gravity.CENTER;
        iconWrap.addView(icon, iconLp);
        item.addView(iconWrap, iconWrapLp);

        // Six destinations share roughly 60dp each on a phone, which is
        // narrower than "Instances" or "Discover" set at 12sp. Clipping
        // mid-word with no ellipsis reads as broken, so let the label
        // shrink to fit and ellipsize at the end as a last resort.
        final TextView label = Ui.text(activity, dest.label, 11,
                theme.onSurfaceVariant, false);
        label.setGravity(Gravity.CENTER_HORIZONTAL);
        label.setSingleLine(true);
        label.setEllipsize(android.text.TextUtils.TruncateAt.END);
        label.setMaxLines(1);
        item.addView(label, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        item.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                setSelected(index, true);
            }
        });
        Motion.press(item);
        item.setTag(R.id.tag_nav_index, Integer.valueOf(index));
        item.setTag(R.id.tag_nav_icon, icon);
        item.setTag(R.id.tag_nav_label, label);
        item.setTag(R.id.tag_nav_pill, pill);
        return item;
    }

    private LinearLayout buildRail(FolaTheme.Spec theme) {
        LinearLayout rail = Ui.column(activity, theme.surfaceLow);
        rail.setGravity(Gravity.CENTER_HORIZONTAL);
        int vpad = Ui.dp(activity, 12);
        rail.setPadding(0, vpad, 0, vpad);

        // The "+" tile opens the rail — the desktop's primary action is a
        // large rounded-square olive tile above the destinations, never a
        // circular FAB parked at the bottom (the video's rail anatomy).
        final TextView fab = fabButton(theme);
        LinearLayout.LayoutParams fabLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 52), Ui.dp(activity, 52));
        fabLp.gravity = Gravity.CENTER_HORIZONTAL;
        fabLp.bottomMargin = Ui.dp(activity, 14);
        rail.addView(fab, fabLp);
        fab.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                openCreateDialog();
            }
        });

        for (int i = 0; i < DESTINATIONS.length; i++) {
            final int index = i;
            LinearLayout item = buildNavItem(theme, DESTINATIONS[i], index);
            rail.addView(item, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        return rail;
    }

    private LinearLayout buildBottomBar(FolaTheme.Spec theme) {
        LinearLayout bar = new LinearLayout(activity);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setBackgroundColor(theme.surfaceLow);
        for (int i = 0; i < BAR_DESTINATIONS; i++) {
            final int index = i;
            LinearLayout item = buildNavItem(theme, DESTINATIONS[i], index);
            bar.addView(item, new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.MATCH_PARENT, 1f));
        }
        // The fifth slot: More — the bottom sheet with Gallery, Servers
        // and whatever else arrives (M3 bars top out at five items).
        LinearLayout more = buildMoreNavItem(theme);
        bar.addView(more, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.MATCH_PARENT, 1f));
        return bar;
    }

    /** The More nav item — the same anatomy as a destination, opening
     *  the bottom sheet instead of a tab. */
    private LinearLayout buildMoreNavItem(FolaTheme.Spec theme) {
        Destination dest = new Destination("more", "More", R.drawable.ic_menu);
        LinearLayout item = buildNavItem(theme, dest, MORE_SLOT);
        // The sheet's own click — replacing the destination tap.
        item.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showMoreSheet();
            }
        });
        return item;
    }

    /** The create-instance tile — a rounded-square olive tile, not a FAB. */
    private TextView fabButton(FolaTheme.Spec theme) {
        TextView fab = new TextView(activity);
        fab.setText("+");
        fab.setTextSize(24);
        fab.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
        fab.setTextColor(theme.onPrimary);
        fab.setGravity(Gravity.CENTER);
        fab.setBackground(Ui.rounded(activity, theme.primaryContainer,
                Ui.dp(activity, 16)));
        Motion.press(fab);
        return fab;
    }

    private void paintNav(FolaTheme.Spec theme) {
        LinearLayout container = rail != null ? rail : navBar;
        if (container == null) {
            return;
        }
        int count = container.getChildCount();
        for (int i = 0; i < count; i++) {
            View child = container.getChildAt(i);
            Object tag = child.getTag(R.id.tag_nav_index);
            if (!(child instanceof LinearLayout) || tag == null) {
                continue;
            }
            int index = ((Integer) tag).intValue();
            ImageView icon = (ImageView) child.getTag(R.id.tag_nav_icon);
            TextView label = (TextView) child.getTag(R.id.tag_nav_label);
            View pill = (View) child.getTag(R.id.tag_nav_pill);
            // On the phone bar, slot 4 is the More item: it stays lit
            // while a sheet destination (Gallery, Servers) is showing.
            boolean moreSlot = rail == null && index == MORE_SLOT;
            boolean active = moreSlot ? selected >= BAR_DESTINATIONS
                    : index == selected;

            icon.setColorFilter(active ? theme.onSecondaryContainer : theme.onSurfaceVariant);
            label.setTextColor(active ? theme.onSecondaryContainer : theme.onSurfaceVariant);
            label.setTypeface(active
                    ? android.graphics.Typeface.DEFAULT_BOLD
                    : android.graphics.Typeface.DEFAULT);

            // The indicator pill morphs between items: active = full pill,
            // inactive = collapsed to a 4dp dot (invisible), spring-eased.
            // A nav painted during construction is still detached — its
            // animator would be dropped and the pills left mid-morph — so
            // paint the end state directly until the bar is in a window.
            if (pill != null) {
                final View target = pill;
                if (Motion.seen || !target.isAttachedToWindow()) {
                    target.setScaleX(active ? 1f : 0.06f);
                    target.setScaleY(active ? 1f : 0.12f);
                    target.setAlpha(active ? 1f : 0f);
                    continue;
                }
                target.animate()
                        .scaleX(active ? 1f : 0.06f)
                        .scaleY(active ? 1f : 0.12f)
                        .alpha(active ? 1f : 0f)
                        .setDuration(Motion.T_SPATIAL)
                        .setInterpolator(Motion.STANDARD_SPATIAL)
                        .start();
            }
        }
    }

    public void setSelected(int index, boolean animate) {
        int previous = selected;
        FolaTheme.Spec theme = FolaApp.get().theme();

        // Resolve the destination before touching the content: a missing
        // tab (there are none left — every destination resolves) keeps the
        // current tab on screen rather than blanking the shell.
        View tab = tabFor(index);
        if (tab == null) {
            // A sheet destination keeps the current tab on screen.
            paintNav(theme);
            return;
        }

        selected = index;
        paintNav(theme);

        // Discord Rich Presence parity: the desktop's sync_discord_presence
        // fires on every nav change. Discover's tab|source detail is
        // published by DiscoverTab.reload() itself (it owns that state).
        switch (index) {
            case 0:
                FolaApp.discordScreen("home", "");
                break;
            case 1:
                FolaApp.discordScreen("instances", "");
                break;
            case 2:
                FolaApp.discordScreen("discover", "");
                break;
            case 3:
                FolaApp.discordScreen("skins", "");
                break;
            default:
                break;
        }

        contentFrame.removeAllViews();
        contentFrame.addView(tab, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        int delta = previous < 0 ? 0 : Integer.signum(index - previous);
        Motion.tabIn(tab, animate ? delta : 0);
    }

    private View tabFor(int index) {
        switch (index) {
            case 0:
                if (homeTab == null) {
                    homeTab = new HomeTab(activity, this, profile);
                }
                homeTab.reload();
                return homeTab;
            case 1:
                if (instancesTab == null) {
                    instancesTab = new InstancesTab(activity, this, profile);
                }
                instancesTab.reload();
                return instancesTab;
            case 2:
                if (discoverTab == null) {
                    discoverTab = new DiscoverTab(activity, this, profile);
                }
                discoverTab.reload();
                return discoverTab;
            case 3:
                if (skinsTab == null) {
                    skinsTab = new SkinsTab(activity, profile);
                }
                skinsTab.reload();
                return skinsTab;
            case 4:
                // Gallery and Servers are the desktop's two unfinished
                // pages — placeholders that say so, top-level like the
                // desktop rail now that they are destinations of their own.
                FolaApp.discordScreen("gallery", "");
                return PlaceholderTab.create(activity, profile, "Gallery",
                        "Screenshots and clips from your instances",
                        R.drawable.ic_photo_library);
            case 5:
                FolaApp.discordScreen("servers", "");
                return PlaceholderTab.create(activity, profile, "Servers",
                        "Saved multiplayer servers",
                        R.drawable.ic_dns);
            default:
                return null;
        }
    }

    // ----------------------------------------------------------------
    // Instance details + the create/prepare pipeline (nightly-5 parity)

    /**
     * A tile click (or a Home card) opens the details view on the
     * Instances tab — the desktop's nav-1 swap.
     */
    public void openInstanceDetails(String rel) {
        setSelected(1, true);
        if (instancesTab == null) {
            instancesTab = new InstancesTab(activity, this, profile);
        }
        if (instancesTab.getViewDetails() != null) {
            // Already showing a details view — go back to the list first.
            instancesTab.closeDetails();
        }
        if (!instancesTab.openDetailsByRel(rel)) {
            showNotice("Could not open " + rel);
        }
    }

    /**
     * The create → prepare → java-picker order (desktop plan §5/§6): the
     * preparing dialog runs the pipeline, then the picker asks for java.
     */
    public void prepareInstance(String rel, JSONObject cfg) {
        String loader = cfg.optString("loader", "Vanilla");
        String loaderVersion = cfg.optString("loader_version", "Latest");
        String gameVersion = cfg.optString("game_version", "");
        new PreparingDialog(activity, rel, loader, loaderVersion, gameVersion,
                new PreparingDialog.Done() {
                    @Override
                    public void onPrepared(String preparedRel, String preparedVersion) {
                        refreshInstances();
                        try {
                            JSONObject check = new JSONObject(
                                    Launcher.javaPickerCheck(preparedRel, preparedVersion));
                            if (!check.optBoolean("show", false)) {
                                showNotice("An installed Java already covers "
                                        + "Minecraft " + preparedVersion + ".");
                                return;
                            }
                            new JavaPickerDialog(activity, preparedRel, preparedVersion,
                                    new Runnable() {
                                        @Override
                                        public void run() {
                                            refreshInstances();
                                        }
                                    }).show();
                        } catch (Exception e) {
                            showNotice("Could not check the Java providers.");
                        }
                    }
                }).show();
    }

    /**
     * The Java Installation card's Browse (Settings > Java): the SAF
     * picker for a java executable — major 0 = the main field, a Java
     * major = that pinned row. The picked answer routes back through
     * {@link #onJavaExecutablePicked(int, String)}.
     */
    public void pickJavaExecutable(int major) {
        if (host() != null) {
            host().pickJavaExecutable(major);
        } else {
            showNotice("No document picker in this context.");
        }
    }

    /** The Browse pick answered: fill the field inside Settings. */
    public void onJavaExecutablePicked(int major, String path) {
        if (settingsLayer != null) {
            settingsLayer.onJavaExecutablePicked(major, path);
        }
    }

    public void pickImport(String rel, String category, boolean folder) {
        if (host() != null) {
            host().pickInstanceImport(rel, category, folder);
        }
    }

    /** Add-more Browse (§8): jump Discover to the serving category tab —
     * the desktop's discover_tab_for: mods → Mods (1), resourcepacks →
     * Resource Packs (2), shaderpacks → Shaders (4), else Modpacks (0). */
    public void browseFor(String tab) {
        int target = 0;
        if ("mods".equals(tab)) {
            target = 1;
        } else if ("resourcepacks".equals(tab)) {
            target = 2;
        } else if ("shaderpacks".equals(tab)) {
            target = 4;
        }
        setSelected(2, true);
        if (discoverTab == null) {
            discoverTab = new DiscoverTab(activity, this, profile);
        }
        discoverTab.openCategory(target);
    }

    private FrameLayout.LayoutParams noticeLayoutParams() {
        FrameLayout.LayoutParams noticeLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL);
        noticeLp.bottomMargin = Ui.dp(activity,
                profile.useNavigationRail() ? 24 : 92);
        return noticeLp;
    }

    /** The bridge's notice lines, surfaced at the shell's bottom edge. */
    public void showNotice(String text) {
        if (text == null || text.isEmpty()) {
            return;
        }
        FolaTheme.Spec theme = FolaApp.get().theme();
        if (shellNotice == null) {
            shellNotice = Ui.text(activity, text, 13, theme.onBackground, false);
            shellNotice.setBackground(Ui.rounded(activity, theme.surfaceHigh, Ui.R_ROW));
            int pad = Ui.dp(activity, 12);
            shellNotice.setPadding(pad, Ui.dp(activity, 8), pad, Ui.dp(activity, 8));
        }
        if (shellNotice.getParent() == null) {
            addView(shellNotice, noticeLayoutParams());
        } else {
            shellNotice.setLayoutParams(noticeLayoutParams());
        }
        shellNotice.setText(text);
        shellNotice.setVisibility(VISIBLE);
        shellNotice.bringToFront();
        shellNotice.removeCallbacks(hideShellNotice);
        shellNotice.postDelayed(hideShellNotice, 3200);
    }

    private final Runnable hideShellNotice = new Runnable() {
        @Override
        public void run() {
            if (shellNotice != null) {
                shellNotice.setVisibility(GONE);
            }
        }
    };

    /** The instances refresh hook for the prepare/group flows. */
    public void refreshInstances() {
        if (instancesTab != null) {
            instancesTab.reload();
        }
        refreshHome();
    }

    /** The Instances tab (the render harness drives the details view). */
    public InstancesTab instancesTab() {
        return instancesTab;
    }

    /** Back from the details view to the Instances list (the render harness). */
    public void closeDetailsTab() {
        if (instancesTab != null && instancesTab.getViewDetails() != null) {
            instancesTab.closeDetails();
        }
    }

    public void refreshHome() {
        if (homeTab != null) {
            homeTab.reload();
        }
    }

    // ----------------------------------------------------------------
    // Overlays (settings + dialogs) + back routing

    public void openSettings(int section) {
        if (settingsLayer == null) {
            settingsLayer = new SettingsLayer(activity, this, profile);
        }
        Motion.reset(settingsLayer);
        settingsLayer.open(section);
        if (settingsLayer.getParent() == null) {
            addView(settingsLayer, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            Motion.screenIn(settingsLayer, true);
        }
        settingsLayer.bringToFront();
        settingsOpen = true;
    }

    public void openCreateDialog() {
        CreateInstanceDialog dialog = new CreateInstanceDialog(activity, this);
        dialog.show();
    }

    public void openAddAccount(String method) {
        AddAccountDialog dialog = new AddAccountDialog(activity, this, method);
        dialog.show();
    }

    /** @return true when the shell handled the back press. */
    public boolean onBack() {
        if (moreSheetOpen && moreSheetLayer != null) {
            hideMoreSheet();
            return true;
        }
        if (consoleFullscreenOpen && consoleFullscreenLayer != null) {
            closeConsoleFullscreen();
            return true;
        }
        if (modPageOpen && modPageLayer != null) {
            closeModPage();
            return true;
        }
        if (settingsOpen && settingsLayer != null && settingsLayer.onBack()) {
            return true;
        }
        if (settingsOpen && settingsLayer != null) {
            closeSettings();
            return true;
        }
        return false;
    }

    // ----------------------------------------------------------------
    // The fullscreen console (the desktop's render_console_fullscreen)

    /**
     * The Console tab's fullscreen toggle: the console opens as ITS OWN
     * UI — this layer covers the whole shell (topbar, nav, page), so
     * nothing behind it can be clicked or scrolled, and the log card
     * owns the entire window. The exit toggle (or back) returns to the
     * details view.
     */
    public void openConsoleFullscreen(InstanceDetailsView source) {
        if (source == null) {
            return;
        }
        closeConsoleFullscreen();
        consoleFullscreenLayer = source.buildConsoleFullscreen();
        Motion.reset(consoleFullscreenLayer);
        addView(consoleFullscreenLayer, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        consoleFullscreenLayer.bringToFront();
        consoleFullscreenOpen = true;
        Motion.screenIn(consoleFullscreenLayer, true);
        FolaApp.discordScreen("console-fullscreen", "");
    }

    /** Back from the fullscreen console to the details view. */
    public void closeConsoleFullscreen() {
        consoleFullscreenOpen = false;
        final View layer = consoleFullscreenLayer;
        if (layer != null) {
            consoleFullscreenLayer = null;
            Motion.fadeOut(layer, new Runnable() {
                @Override
                public void run() {
                    if (!consoleFullscreenOpen && layer.getParent() == MainView.this) {
                        removeView(layer);
                    }
                }
            });
        }
    }

    // ----------------------------------------------------------------
    // The Discover mod page (the desktop's modpage.rs)

    /**
     * A Discover Install click (everything except modpacks) opens the
     * mod page: the project's files, the version/loader/file pickers and
     * the install-into-matching-instance flow.
     */
    public void openModPage(JSONObject item) {
        if (item == null) {
            return;
        }
        closeModPage();
        modPageLayer = new ModPageView(activity, this, item, profile);
        addView(modPageLayer, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        modPageLayer.bringToFront();
        modPageOpen = true;
    }

    /** Back from the mod page to Discover. */
    public void closeModPage() {
        modPageOpen = false;
        final ModPageView layer = modPageLayer;
        if (layer != null) {
            modPageLayer = null;
            Motion.fadeOut(layer, new Runnable() {
                @Override
                public void run() {
                    if (!modPageOpen && layer.getParent() == MainView.this) {
                        removeView(layer);
                    }
                }
            });
        }
    }

    public void closeSettings() {
        settingsOpen = false;
        final SettingsLayer layer = settingsLayer;
        if (layer != null) {
            layer.close();
            Motion.fadeOut(layer, new Runnable() {
                @Override
                public void run() {
                    if (!settingsOpen && layer.getParent() == MainView.this) {
                        removeView(layer);
                    }
                }
            });
        }
        refreshAccountChip();
    }

    /** The account chip refresh hook for dialogs that sign accounts in. */
    public void refreshAccounts() {
        refreshAccountChip();
        if (homeTab != null) {
            homeTab.reload();
        }
    }

    // ----------------------------------------------------------------
    // Host plumbing

    private org.fola.folamc.MainActivity host() {
        return (org.fola.folamc.MainActivity) activity;
    }

    // ----------------------------------------------------------------
    // Modpack import + launcher import (the create dialog's three flows)

    /**
     * "Upload a modpack" (§ create dialog): the SAF archive picker —
     * the picked file is staged into the cache, then the inspect +
     * destination + install flow runs.
     */
    public void pickModpackFile() {
        if (host() != null) {
            host().pickModpackArchive();
        }
    }

    /**
     * The staged modpack's inspect (worker) → the import dialog with
     * the derived name/version/loader; errors surface as a notice.
     */
    public void importModpack(final String stagedPath) {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() {
                return Launcher.modpackInspect(stagedPath);
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                org.json.JSONObject parsed;
                try {
                    parsed = new org.json.JSONObject(raw == null ? "" : raw);
                } catch (Exception e) {
                    parsed = new org.json.JSONObject();
                }
                if (parsed.optBoolean("ok")) {
                    new org.fola.folamc.ui.dialogs.ModpackImportDialog(
                            activity, MainView.this, parsed).show();
                } else {
                    showNotice(parsed.optString("error",
                            "Could not read the modpack."));
                }
            }
        });
    }

    /**
     * "Import instance" (§ create dialog): the SAF folder picker — the
     * picked launcher folder is staged, then the bridge's
     * import_launcher_paths scans it (Prism, CurseForge, …).
     */
    public void pickLauncherFolder() {
        if (host() != null) {
            host().pickLauncherImportFolder();
        }
    }

    /** The staged launcher folder's import (worker) → the count notice. */
    public void importLauncherFolder(final String stagedPath) {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                org.json.JSONArray paths = new org.json.JSONArray();
                paths.put(stagedPath);
                return Launcher.instancesImport(paths.toString());
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                org.json.JSONObject parsed;
                try {
                    parsed = new org.json.JSONObject(raw == null ? "" : raw);
                } catch (Exception e) {
                    parsed = new org.json.JSONObject();
                }
                if (parsed.optBoolean("ok")) {
                    int imported = parsed.optInt("imported", 0);
                    showNotice("Imported " + imported + " instance"
                            + (imported == 1 ? "" : "s") + ".");
                    refreshInstances();
                } else {
                    showNotice(parsed.optString("error",
                            "The import failed."));
                }
            }
        });
    }

    private String launcherVersion() {
        return FolaApp.get().version();
    }
}
