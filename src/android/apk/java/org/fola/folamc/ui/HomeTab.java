package org.fola.folamc.ui;

import android.app.Activity;
import android.graphics.Color;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.Engine;
import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * The Home tab — the desktop's hero (welcome badge, the Create-instance
 * split button), the mobile-engine card (the P0 probe lives on as a
 * status line), the "Your instances" card row, and the import footer,
 * all over the animated 11-shape background.
 */
public final class HomeTab extends FrameLayout {

    private final Activity activity;
    private final MainView shell;
    private DeviceProfile profile;
    private LinearLayout content;
    private LinearLayout instancesRow;
    private TextView instancesCount;
    private LinearLayout engineCard;
    private LinearLayout javaWarning;
    private boolean built;
    private JSONArray lastTiles;
    private boolean javaWarningShown;

    public HomeTab(Activity activity, MainView shell) {
        this(activity, shell, DeviceProfile.of(activity.getResources()));
    }

    public HomeTab(Activity activity, MainView shell, DeviceProfile profile) {
        super(activity);
        this.activity = activity;
        this.shell = shell;
        this.profile = profile != null ? profile : DeviceProfile.of(activity.getResources());
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        build();
    }

    /** Re-flow the page paddings and card sizes on rotation/fold/resize. */
    public void applyProfile(DeviceProfile newProfile) {
        if (newProfile == null) {
            return;
        }
        boolean wasBuilt = built;
        this.profile = newProfile;
        removeAllViews();
        build();
        built = wasBuilt;
        // Repaint the loaded state immediately with the new geometry; the
        // shell still reloads the tab when it becomes visible.
        if (lastTiles != null) {
            paintInstances(lastTiles);
        }
        javaWarning.setVisibility(javaWarningShown ? View.VISIBLE : View.GONE);
    }

    private void build() {
        FolaTheme.Spec theme = FolaApp.get().theme();
        setBackgroundColor(theme.background);

        // The drifting shapes behind everything.
        addView(new HomeBackgroundView(activity), new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        android.widget.ScrollView scroll = new android.widget.ScrollView(activity);
        content = Ui.column(activity, 0);
        int hpad = Ui.dp(activity, profile.pageSidePaddingDp(24));
        // With a rail (no bottom bar) the last card would sit under the
        // gesture bar; on a phone the bar already stands above it.
        SafeInsets.pad(content, hpad, Ui.dp(activity, 20), hpad, Ui.dp(activity, 24),
                SafeInsets.SIDES | (profile.useNavigationRail() ? SafeInsets.BOTTOM : 0));
        scroll.addView(content, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        addView(scroll, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        // ── the hero ──────────────────────────────────────────────────────
        LinearLayout hero = Ui.column(activity, 0);
        hero.setGravity(Gravity.CENTER_HORIZONTAL);

        FrameLayout badge = new FrameLayout(activity);
        badge.setBackground(Ui.rounded(activity, theme.primaryContainer, 30));
        int badgeSize = Ui.dp(activity, 90);
        android.widget.ImageView play = new android.widget.ImageView(activity);
        play.setImageResource(R.drawable.ic_sports_esports);
        play.setColorFilter(theme.onPrimaryContainer);
        FrameLayout.LayoutParams playLp = new FrameLayout.LayoutParams(
                Ui.dp(activity, 46), Ui.dp(activity, 46), Gravity.CENTER);
        badge.addView(play, playLp);

        FrameLayout tertiary = new FrameLayout(activity);
        tertiary.setBackground(Ui.rounded(activity, theme.tertiaryContainer, 16));
        int tertiarySize = Ui.dp(activity, 32);
        android.widget.ImageView spark = new android.widget.ImageView(activity);
        spark.setImageResource(R.drawable.ic_auto_awesome);
        spark.setColorFilter(theme.onTertiaryContainer);
        tertiary.addView(spark, new FrameLayout.LayoutParams(
                Ui.dp(activity, 16), Ui.dp(activity, 16), Gravity.CENTER));
        FrameLayout.LayoutParams tertiaryLp = new FrameLayout.LayoutParams(
                tertiarySize, tertiarySize, Gravity.BOTTOM | Gravity.END);
        badge.addView(tertiary, tertiaryLp);

        hero.addView(badge, new LinearLayout.LayoutParams(badgeSize, badgeSize));

        TextView welcome = Ui.text(activity, "Welcome to FolaMC", 24, theme.onBackground, true);
        LinearLayout.LayoutParams welcomeLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        welcomeLp.gravity = Gravity.CENTER_HORIZONTAL;
        welcomeLp.topMargin = Ui.dp(activity, 12);
        hero.addView(welcome, welcomeLp);

        TextView ready = Ui.text(activity, "Ready to start playing?",
                15, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams readyLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        readyLp.gravity = Gravity.CENTER_HORIZONTAL;
        readyLp.topMargin = Ui.dp(activity, 2);
        hero.addView(ready, readyLp);

        content.addView(hero, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The hero action: the Create-instance split button + menu.
        TextView create = ModeSelectView.pillButton(activity, "Create instance",
                theme.primary, theme.onPrimary, 26);
        LinearLayout.LayoutParams createLp = new LinearLayout.LayoutParams(
                Ui.fitWidthPx(activity, 220, 24), Ui.dp(activity, 52));
        createLp.gravity = Gravity.CENTER_HORIZONTAL;
        createLp.topMargin = Ui.dp(activity, 16);
        content.addView(create, createLp);
        create.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                shell.openCreateDialog();
            }
        });

        LinearLayout createRow = Ui.row(activity);
        createRow.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams rowLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        rowLp.topMargin = Ui.dp(activity, 4);
        createRow.addView(link("Custom setup", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                shell.openCreateDialog();
            }
        }));
        TextView dot = Ui.text(activity, "  \u00B7  ", 12, theme.onSurfaceFaint, false);
        createRow.addView(dot);
        createRow.addView(link("Import instance", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                shell.openCreateDialog();
            }
        }));
        content.addView(createRow, rowLp);

        // ── the mobile engine card (the P0 probe, reborn) ───────────────
        engineCard = Ui.column(activity, 0);
        engineCard.setBackground(Ui.rounded(activity, theme.surface, 16));
        int pad = Ui.dp(activity, 14);
        engineCard.setPadding(pad, pad, pad, pad);
        LinearLayout.LayoutParams engineLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        engineLp.topMargin = Ui.dp(activity, 20);
        content.addView(engineCard, engineLp);
        fillEngineCard();

        // ── Your instances ────────────────────────────────────────────
        LinearLayout header = Ui.row(activity);
        android.widget.ImageView mark = new android.widget.ImageView(activity);
        mark.setImageResource(R.drawable.ic_inventory_2);
        mark.setColorFilter(theme.onSurfaceVariant);
        LinearLayout.LayoutParams markLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 20), Ui.dp(activity, 20));
        markLp.rightMargin = Ui.dp(activity, 8);
        header.addView(mark, markLp);

        TextView title = Ui.text(activity, "Your instances", 16, theme.onBackground, true);
        header.addView(title, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        instancesCount = Ui.text(activity, "(0)", 14, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams countLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        countLp.leftMargin = Ui.dp(activity, 6);
        header.addView(instancesCount, countLp);

        LinearLayout.LayoutParams headerLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        headerLp.topMargin = Ui.dp(activity, 24);
        headerLp.bottomMargin = Ui.dp(activity, 8);
        content.addView(header, headerLp);

        // The desktop's java-runtime-warning card: hidden while a Java
        // exists (detected, managed, or an engine bundle), shown with the
        // exact desktop copy when none does. Checked on every reload.
        javaWarning = Ui.row(activity, theme.surfaceHigh);
        javaWarning.setBackground(Ui.rounded(activity, theme.surfaceHigh, 20));
        int warnPad = Ui.dp(activity, 18);
        javaWarning.setPadding(warnPad, warnPad, warnPad, warnPad);
        javaWarning.setVisibility(View.GONE);
        android.widget.ImageView warnIcon = new android.widget.ImageView(activity);
        warnIcon.setImageResource(R.drawable.ic_warning);
        warnIcon.setColorFilter(theme.onSurfaceVariant);
        LinearLayout.LayoutParams warnIconLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 20), Ui.dp(activity, 20));
        warnIconLp.rightMargin = Ui.dp(activity, 12);
        javaWarning.addView(warnIcon, warnIconLp);
        LinearLayout warnTexts = Ui.column(activity, 0);
        warnTexts.addView(Ui.text(activity, "No Java runtime detected",
                14, theme.onBackground, true));
        TextView warnBody = Ui.text(activity,
                "FolaMC can install a JDK for you before the first launch.",
                12, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams warnBodyLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        warnBodyLp.topMargin = Ui.dp(activity, 2);
        warnTexts.addView(warnBody, warnBodyLp);
        javaWarning.addView(warnTexts, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        TextView warnAction = Ui.text(activity, "Install Java",
                13, theme.primary, true);
        warnAction.setPadding(Ui.dp(activity, 8), Ui.dp(activity, 8),
                Ui.dp(activity, 8), Ui.dp(activity, 8));
        javaWarning.addView(warnAction, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        warnAction.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                shell.openSettings(
                        org.fola.folamc.ui.settings.SettingsLayer.SECTION_JAVA_INSTALLATION);
            }
        });
        LinearLayout.LayoutParams warnLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        warnLp.topMargin = Ui.dp(activity, 12);
        warnLp.bottomMargin = Ui.dp(activity, 4);
        content.addView(javaWarning, warnLp);

        HorizontalScrollView scroller = new HorizontalScrollView(activity);
        scroller.setHorizontalScrollBarEnabled(false);
        instancesRow = new LinearLayout(activity);
        instancesRow.setOrientation(LinearLayout.HORIZONTAL);
        scroller.addView(instancesRow, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        content.addView(scroller, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // ── footer: the import pitch ─────────────────────────────────
        LinearLayout footer = Ui.column(activity, 0);
        footer.setGravity(Gravity.CENTER_HORIZONTAL);
        TextView pitch = Ui.text(activity, "Escaping another launcher?",
                14, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams pitchLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        pitchLp.gravity = Gravity.CENTER_HORIZONTAL;
        pitchLp.topMargin = Ui.dp(activity, 28);
        footer.addView(pitch, pitchLp);

        TextView importButton = ModeSelectView.pillButton(activity, "Import from launcher",
                theme.secondaryContainer, theme.onSecondaryContainer, 22);
        LinearLayout.LayoutParams importLp = new LinearLayout.LayoutParams(
                Ui.fitWidthPx(activity, 220, 24), Ui.dp(activity, 48));
        importLp.gravity = Gravity.CENTER_HORIZONTAL;
        importLp.topMargin = Ui.dp(activity, 8);
        importLp.bottomMargin = Ui.dp(activity, 12);
        footer.addView(importButton, importLp);
        importButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                shell.openCreateDialog();
            }
        });
        content.addView(footer, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The hero, cards and footer rise in sequence (M3E stagger).
        Motion.stagger(content, 56);

        built = true;
    }

    /** A small tonal text link (the split-button menu entries on phones). */
    private TextView link(String label, View.OnClickListener click) {
        TextView view = Ui.text(activity, label, 12, FolaApp.get().theme().primary, true);
        view.setPadding(0, Ui.dp(activity, 8), 0, Ui.dp(activity, 8));
        view.setOnClickListener(click);
        return view;
    }

    private void fillEngineCard() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        engineCard.removeAllViews();
        try {
            String version = Engine.nativeVersion();
            String probe = Engine.nativeProbe();
            String firstLine = probe.split("\n")[0].trim();
            LinearLayout row = Ui.row(activity);
            android.widget.ImageView icon = new android.widget.ImageView(activity);
            icon.setImageResource(R.drawable.ic_deployed_code);
            icon.setColorFilter(theme.onSecondaryContainer);
            LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                    Ui.dp(activity, 20), Ui.dp(activity, 20));
            iconLp.rightMargin = Ui.dp(activity, 10);
            row.addView(icon, iconLp);
            TextView name = Ui.text(activity, "FolaMC Mobile Java Engine",
                    14, theme.onBackground, true);
            row.addView(name, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            engineCard.addView(row, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            // Keep the version on its own line and the probe line under it:
            // joined with a separator they wrapped to a short second line
            // ("mobile Java engine") that read as a stray fragment.
            TextView status = Ui.text(activity,
                    version + "\n" + firstLine,
                    12, theme.onSurfaceVariant, false);
            status.setLineSpacing(Ui.dp(activity, 2), 1f);
            engineCard.addView(status, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            // The Rust engine beside the Java one: Horizon as a separate
            // Android app, downloaded, verified and installed from here.
            TextView divider = new TextView(activity);
            divider.setBackgroundColor(theme.surfaceHigh);
            LinearLayout.LayoutParams dividerLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 1));
            dividerLp.topMargin = Ui.dp(activity, 10);
            dividerLp.bottomMargin = Ui.dp(activity, 10);
            engineCard.addView(divider, dividerLp);
            LinearLayout rustRow = Ui.row(activity);
            TextView rustName = Ui.text(activity, "Rust engine · Horizon",
                    14, theme.onBackground, true);
            rustRow.addView(rustName, new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            TextView manage = Ui.text(activity, "Manage", 13, theme.primary, true);
            rustRow.addView(manage, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT));
            engineCard.addView(rustRow, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            final TextView rustStatus = Ui.text(activity, "Checking this device…",
                    12, theme.onSurfaceVariant, false);
            engineCard.addView(rustStatus, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            View.OnClickListener open = new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    new org.fola.folamc.ui.dialogs.RustEngineDialog(activity).show();
                    FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                        @Override
                        public String run() {
                            return Launcher.rustEngineState();
                        }
                    }, new FolaApp.Ui<String>() {
                        @Override
                        public void onUi(String json) {
                            paintRustStatus(rustStatus, json);
                        }
                    });
                }
            };
            manage.setOnClickListener(open);
            rustName.setOnClickListener(open);
            FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                @Override
                public String run() {
                    return Launcher.rustEngineState();
                }
            }, new FolaApp.Ui<String>() {
                @Override
                public void onUi(String json) {
                    paintRustStatus(rustStatus, json);
                }
            });
        } catch (Throwable missing) {
            TextView status = Ui.text(activity,
                    "Native library not loaded \u2014 the APK is missing "
                            + "libfolamc_mobile.so for this device's ABI.",
                    12, theme.error, false);
            status.setLineSpacing(Ui.dp(activity, 2), 1f);
            engineCard.addView(status, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
    }

    /** The Rust engine line: the installed build, or what the channel offers. */
    static void paintRustStatus(TextView view, String json) {
        try {
            org.json.JSONObject state = new org.json.JSONObject(json);
            String installed = state.optString("installed_version", "");
            if (!installed.isEmpty()) {
                view.setText("Installed: " + installed);
                return;
            }
            org.json.JSONObject latest = state.optJSONObject("latest");
            view.setText(latest == null
                    ? "No Android build is published on the engine channel yet."
                    : "Not installed · " + latest.optString("version", "") + " is available");
        } catch (Exception e) {
            view.setText("The engine state could not be read.");
        }
    }

    /** Refresh the instance row + engine card (called on tab select). */
    public void reload() {
        if (!built) {
            return;
        }
        FolaApp.get().call(new FolaApp.LauncherCall<JSONArray>() {
            @Override
            public JSONArray run() throws Exception {
                return new JSONObject(Launcher.instancesListTiles())
                        .optJSONArray("tiles");
            }
        }, new FolaApp.Ui<JSONArray>() {
            @Override
            public void onUi(JSONArray tiles) {
                paintInstances(tiles);
            }
        });
        // The desktop's java-runtime-warning rule (detect any java, a
        // managed install, or an engine bundle — all count as found).
        FolaApp.get().call(new FolaApp.LauncherCall<Boolean>() {
            @Override
            public Boolean run() {
                try {
                    return new JSONObject(Launcher.javaHomeWarning())
                            .optBoolean("show", false);
                } catch (Exception e) {
                    return Boolean.FALSE;
                }
            }
        }, new FolaApp.Ui<Boolean>() {
            @Override
            public void onUi(Boolean show) {
                javaWarningShown = Boolean.TRUE.equals(show);
                javaWarning.setVisibility(
                        javaWarningShown ? View.VISIBLE : View.GONE);
            }
        });
    }

    private void paintInstances(JSONArray tiles) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        lastTiles = tiles;
        instancesRow.removeAllViews();
        int count = tiles == null ? 0 : tiles.length();
        instancesCount.setText("(" + count + ")");
        if (count == 0) {
            TextView empty = Ui.text(activity,
                    "No instances yet \u2014 create one, or install from Discover.",
                    13, theme.onSurfaceVariant, false);
            // A wrap-content width inside a horizontal row cannot wrap, so
            // this sentence was clipped mid-word ("...or insta"). Match the
            // parent and let it break onto a second line.
            instancesRow.addView(empty, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return;
        }
        for (int i = 0; i < count; i++) {
            JSONObject tile = tiles.optJSONObject(i);
            if (tile == null) {
                continue;
            }
            // Fixed-width cards: a wrap-content row must never let
            // match-parent children size against an unbounded spec.
            instancesRow.addView(instanceCard(tile, theme),
                    new LinearLayout.LayoutParams(
                            Ui.dp(activity, profile.homeCardSizeDp()),
                            ViewGroup.LayoutParams.WRAP_CONTENT));
            android.view.View gap = new android.view.View(activity);
            instancesRow.addView(gap, new LinearLayout.LayoutParams(
                    Ui.dp(activity, 12), 0));
        }
        // Instance cards rise in one after another.
        Motion.stagger(instancesRow, 60);
    }

    /** One instance card (plan §6): a plain click opens the details view. */
    private LinearLayout instanceCard(final JSONObject tile, FolaTheme.Spec theme) {
        final String rel = tile.optString("rel", "");
        final JSONObject cfg = tile.optJSONObject("cfg") == null
                ? new JSONObject() : tile.optJSONObject("cfg");
        LinearLayout card = Ui.column(activity, 0);
        card.setBackground(Ui.rounded(activity, theme.surface, 16));
        int pad = Ui.dp(activity, 12);
        card.setPadding(pad, pad, pad, pad);

        String bgHex = cfg.optString("icon_bg", "#6750A4");
        int bg = FolaTheme.parseHex(bgHex, 0xFF6750A4);

        FrameLayout iconTile = new FrameLayout(activity);
        iconTile.setBackground(Ui.rounded(activity, bg, 13));
        int tileSize = Ui.dp(activity, 36);
        android.widget.ImageView symbol = new android.widget.ImageView(activity);
        symbol.setImageResource(R.drawable.ic_deployed_code);
        symbol.setColorFilter(0xFF211A2E);
        iconTile.addView(symbol, new FrameLayout.LayoutParams(
                Ui.dp(activity, 19), Ui.dp(activity, 19), Gravity.CENTER));
        card.addView(iconTile, new LinearLayout.LayoutParams(tileSize, tileSize));

        TextView name = Ui.text(activity, cfg.optString("name", "Instance"),
                14, theme.onBackground, true);
        name.setSingleLine(true);
        name.setEllipsize(android.text.TextUtils.TruncateAt.END);
        LinearLayout.LayoutParams nameLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        nameLp.topMargin = Ui.dp(activity, 8);
        card.addView(name, nameLp);

        String meta = cfg.optString("loader", "Vanilla")
                + " \u00B7 " + cfg.optString("game_version", "");
        card.addView(Ui.text(activity, meta, 12, theme.onSurfaceVariant, false),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        String created = "Created " + Ui.relativeTime(cfg.optString("created_at", ""));
        card.addView(Ui.text(activity, created, 11, theme.onSurfaceFaint, false),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // §6: the card's body opens the details view (the desktop's rule).
        card.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                shell.openInstanceDetails(rel);
            }
        });
        Motion.press(card);

        return card;
    }
}
