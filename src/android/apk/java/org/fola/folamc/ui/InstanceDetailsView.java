package org.fola.folamc.ui;

import android.app.Activity;
import android.graphics.Typeface;
import android.text.SpannableStringBuilder;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.dialogs.ExportDialog;
import org.fola.folamc.ui.dialogs.JavaPickerDialog;
import org.fola.folamc.ui.dialogs.ModUpdatesDialog;
import org.fola.folamc.ui.dialogs.PreparingDialog;
import org.fola.folamc.ui.dialogs.ProfileEditorDialog;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * The instance details view (desktop plan §6–§8, the Dec-23 desktop UI):
 * the header with the icon, name, loader · game version · group ·
 * created, and the Ready / Not prepared chip; ONE Play split button —
 * the main segment is the primary action (Play once prepared, Prepare
 * before that) and the dropdown carries Build, Customise instance and
 * Export instance…; the type-specific content tabs as ONE connected
 * segmented strip (edge to edge, persistent icons, the Add more… action
 * on its own row under it, right-aligned); the recycled entry list with
 * per-entry delete and per-category empty states; and the Console tab —
 * word-wrapped lines, a Copy button with the 1.6 s "Copied" receipt on
 * both headers, and a fullscreen console that opens as its own UI (the
 * shell's topbar / nav unmount behind it). Tab switches get the ~260 ms
 * slide + fade from the direction of travel; listings are cached in this
 * view and re-scanned on open, tab switch, import and delete — never per
 * frame.
 */
public final class InstanceDetailsView extends FrameLayout {

    /** The longest run of characters left un-broken inside a console line. */
    private static final int CONSOLE_TOKEN_CHUNK = 96;

    private final Activity activity;
    private final MainView shell;
    private final Runnable onBack;
    private final String rel;
    private final JSONObject cfg;
    private DeviceProfile profile;

    private LinearLayout header;
    private LinearLayout splitButtonRow;
    private LinearLayout tabStripRow;      // the Add-more row under the strip
    private LinearLayout tabStrip;
    private LinearLayout contentArea;
    private TextView metaLine;
    private ScrollView scroller;
    private TextView statusChip;
    private LinearLayout mainSegment;

    private final java.util.ArrayList<String> tabs =
            new java.util.ArrayList<String>();
    private int selectedTab;
    private JSONObject details;   // the instanceDetails(rel) payload
    private boolean prepared;
    private long copiedAtMs;      // the Copy receipt clock

    public InstanceDetailsView(Activity activity, MainView shell,
                               JSONObject tile, Runnable onBack) {
        this(activity, shell, tile, onBack, DeviceProfile.of(activity.getResources()));
    }

    public InstanceDetailsView(Activity activity, MainView shell,
                               JSONObject tile, Runnable onBack,
                               DeviceProfile profile) {
        super(activity);
        this.activity = activity;
        this.shell = shell;
        this.onBack = onBack;
        this.cfg = tile.optJSONObject("cfg") == null
                ? new JSONObject() : tile.optJSONObject("cfg");
        this.rel = tile.optString("rel", "");
        this.profile = profile != null ? profile : DeviceProfile.of(activity.getResources());
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        prepared = cfg.optBoolean("prepared", true);
        buildTabs();
        build();
        reload();
    }

    /**
     * Re-flow the details view on rotation/fold/resize while keeping the
     * selected tab, loaded payload, prepared state and console receipt.
     */
    public void applyProfile(DeviceProfile newProfile) {
        if (newProfile == null) {
            return;
        }
        int keepScroll = scroller != null ? scroller.getScrollY() : 0;
        this.profile = newProfile;
        removeAllViews();
        build();
        FolaTheme.Spec theme = FolaApp.get().theme();
        if (details == null) {
            contentArea.addView(Ui.text(activity, "Loading\u2026", 13,
                    theme.onSurfaceVariant, false), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT));
        } else {
            paintContent(theme);
        }
        if (keepScroll > 0 && scroller != null) {
            final ScrollView target = scroller;
            final int y = keepScroll;
            target.post(new Runnable() {
                @Override
                public void run() {
                    target.scrollTo(0, Math.max(0, y));
                }
            });
        }
    }

    /** The §7 tab set — the desktop's detail_tabs exactly: Vanilla shows
     * Mods / Screenshots / Resourcepacks / World / Console; every other
     * loader adds Shaderpacks after Resourcepacks. */
    private void buildTabs() {
        tabs.clear();
        tabs.add("mods");
        tabs.add("screenshots");
        tabs.add("resourcepacks");
        if (!"Vanilla".equals(cfg.optString("loader", "Vanilla"))) {
            tabs.add("shaderpacks");
        }
        tabs.add("world");
        tabs.add("console");
    }

    private void build() {
        FolaTheme.Spec theme = FolaApp.get().theme();
        setBackgroundColor(theme.background);

        LinearLayout column = Ui.column(activity, 0);
        int hpad = Ui.dp(activity, profile.pageSidePaddingDp(20));
        int bpad = profile.useNavigationRail() ? 32 : 88;
        // Under the shell's topbar (which owns the status-bar inset); with
        // a rail and no bottom bar the content ends at the gesture bar.
        SafeInsets.pad(column, hpad, Ui.dp(activity, 14), hpad, Ui.dp(activity, bpad),
                SafeInsets.SIDES | (profile.useNavigationRail() ? SafeInsets.BOTTOM : 0));

        // ── header: back, icon, name + meta, status chip ────────────────
        header = Ui.row(activity);
        column.addView(header, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        paintHeader(theme);

        // ── ONE Play split button (its own row under the header — the
        //    phone surface; the desktop docks it in the header's tail).
        splitButtonRow = Ui.column(activity, 0);
        LinearLayout.LayoutParams splitLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(splitLp, activity, 0, 12, 0, 0);
        column.addView(splitButtonRow, splitLp);
        paintSplitButton(theme);

        // ── the connected segmented strip (no scroll container: it fills
        //    the row edge to edge like an M3 navigation bar).
        tabStrip = Ui.row(activity);
        LinearLayout.LayoutParams stripLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(stripLp, activity, 0, 14, 0, 0);
        column.addView(tabStrip, stripLp);
        paintTabs(theme);

        // The Add-more row under the strip (right-aligned).
        tabStripRow = Ui.row(activity);
        LinearLayout.LayoutParams addRowLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(addRowLp, activity, 0, 8, 0, 8);
        column.addView(tabStripRow, addRowLp);
        paintAddRow(theme);

        // ── content ────────────────────────────────────────────────────────
        contentArea = Ui.column(activity, 0);
        column.addView(contentArea, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        scroller = new ScrollView(activity);
        scroller.addView(column, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        addView(scroller, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    private void paintHeader(FolaTheme.Spec theme) {
        header.removeAllViews();

        View back = Ui.iconButton(activity, R.drawable.ic_arrow_back,
                theme.onSurfaceVariant, "Back to the Instances list",
                new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        if (onBack != null) {
                            onBack.run();
                        }
                    }
                });
        header.addView(back, new LinearLayout.LayoutParams(
                Ui.dp(activity, 44), Ui.dp(activity, 44)));

        int bg = FolaTheme.parseHex(cfg.optString("icon_bg", "#6750A4"), 0xFF6750A4);
        FrameLayout iconTile = new FrameLayout(activity);
        iconTile.setBackground(Ui.rounded(activity, bg, 13));
        android.widget.ImageView symbol = new android.widget.ImageView(activity);
        symbol.setImageResource(R.drawable.ic_deployed_code);
        symbol.setColorFilter(0xFF211A2E);
        iconTile.addView(symbol, new FrameLayout.LayoutParams(
                Ui.dp(activity, 24), Ui.dp(activity, 24), Gravity.CENTER));
        LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 48), Ui.dp(activity, 48));
        iconLp.leftMargin = Ui.dp(activity, 6);
        header.addView(iconTile, iconLp);

        LinearLayout texts = Ui.column(activity, 0);
        LinearLayout.LayoutParams textsLp = new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        textsLp.leftMargin = Ui.dp(activity, 12);
        // Single-line + ellipsize: the status chip rides the same row, so
        // a long name must yield, not push it off.
        TextUtils.TruncateAt ellipsize = TextUtils.TruncateAt.END;
        TextView titleText = Ui.text(activity, cfg.optString("name", rel),
                18, theme.onBackground, true);
        titleText.setMaxLines(1);
        titleText.setEllipsize(ellipsize);
        texts.addView(titleText, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        metaLine = Ui.text(activity, meta(), 12, theme.onSurfaceVariant, false);
        metaLine.setMaxLines(1);
        metaLine.setEllipsize(ellipsize);
        texts.addView(metaLine, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        header.addView(texts, textsLp);

        statusChip = Ui.pill(activity, prepared ? "Ready" : "Not prepared",
                prepared ? theme.onPrimaryContainer : theme.onErrorContainer,
                prepared ? theme.primaryContainer : theme.errorContainer);
        LinearLayout.LayoutParams chipLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        chipLp.leftMargin = Ui.dp(activity, 8);
        header.addView(statusChip, chipLp);
    }

    /** loader · game version · in group · created X (the desktop's meta). */
    private String meta() {
        String group = rel.contains("/")
                ? rel.substring(0, rel.lastIndexOf('/')) : "";
        String created = Ui.relativeTime(cfg.optString("created_at", ""));
        return cfg.optString("loader", "Vanilla") + " \u00B7 "
                + cfg.optString("game_version", "")
                + (group.isEmpty() ? " \u00B7 No group" : " \u00B7 in " + group)
                + (created.isEmpty() ? "" : " \u00B7 created " + created);
    }

    // ── ONE split button: Play/Prepare + the action dropdown ────────────

    /**
     * The Play split button (desktop picture 2): the main segment IS the
     * primary action — Play (play_arrow) once prepared, Prepare
     * (download) before that — and the chevron opens the dropdown:
     * Build (re-runs the prepare flow), Customise instance (the visual
     * profile editor) and Export instance….
     */
    private void paintSplitButton(FolaTheme.Spec theme) {
        if (splitButtonRow == null) {
            return;
        }
        splitButtonRow.removeAllViews();

        LinearLayout split = Ui.row(activity);
        split.setBackground(Ui.rounded(activity, theme.primary, 22));

        mainSegment = Ui.row(activity);
        mainSegment.setGravity(Gravity.CENTER);
        mainSegment.setPadding(Ui.dp(activity, 18), 0, Ui.dp(activity, 14), 0);
        ImageView mainIcon = new ImageView(activity);
        mainIcon.setImageResource(prepared
                ? R.drawable.ic_play_arrow : R.drawable.ic_download);
        mainIcon.setColorFilter(theme.onPrimary);
        mainSegment.addView(mainIcon, new LinearLayout.LayoutParams(
                Ui.dp(activity, 20), Ui.dp(activity, 20)));
        TextView mainLabel = Ui.text(activity,
                prepared ? "Play" : "Prepare", 14, theme.onPrimary, true);
        LinearLayout.LayoutParams labelLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        labelLp.leftMargin = Ui.dp(activity, 8);
        mainSegment.addView(mainLabel, labelLp);
        mainSegment.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (prepared) {
                    launch();
                } else {
                    shell.prepareInstance(rel, cfg);
                }
            }
        });
        Motion.press(mainSegment);
        split.addView(mainSegment, new LinearLayout.LayoutParams(
                0, Ui.dp(activity, 46), 1f));

        // The hairline seam between the segments.
        View seam = new View(activity);
        seam.setBackgroundColor((theme.onPrimary & 0x00FFFFFF) | 0x33000000);
        split.addView(seam, new LinearLayout.LayoutParams(
                Ui.dp(activity, 1), Ui.dp(activity, 24)));

        FrameLayout chevron = new FrameLayout(activity);
        ImageView chevronIcon = new ImageView(activity);
        chevronIcon.setImageResource(R.drawable.ic_expand_more);
        chevronIcon.setColorFilter(theme.onPrimary);
        chevron.addView(chevronIcon, new FrameLayout.LayoutParams(
                Ui.dp(activity, 22), Ui.dp(activity, 22), Gravity.CENTER));
        chevron.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showActionMenu(v);
            }
        });
        Motion.press(chevron);
        split.addView(chevron, new LinearLayout.LayoutParams(
                Ui.dp(activity, 44), Ui.dp(activity, 46)));

        splitButtonRow.addView(split, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    /** The split button's dropdown: Build / Customise / Export (1:1). */
    private void showActionMenu(View anchor) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout menu = Ui.column(activity, 0);
        menu.setBackground(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        int pad = Ui.dp(activity, 8);
        menu.setPadding(pad, pad, pad, pad);
        menu.addView(menuRow(theme, "Build", "Download or verify the game files",
                R.drawable.ic_construction, new Runnable() {
                    @Override
                    public void run() {
                        shell.prepareInstance(rel, cfg);
                    }
                }));
        menu.addView(menuRow(theme, "Customise instance",
                "Icon, name, jar, index, LWJGL, log, modloader",
                R.drawable.ic_edit, new Runnable() {
                    @Override
                    public void run() {
                        new ProfileEditorDialog(activity, rel,
                                new ProfileEditorDialog.Saved() {
                                    @Override
                                    public void onSaved() {
                                        shell.showNotice(
                                                "Instance updated \u2014 the launch profile is saved.");
                                        shell.refreshInstances();
                                        onInstanceChanged();
                                    }
                                }).show();
                    }
                }));
        menu.addView(menuRow(theme, "Export instance\u2026",
                "Pack the content to share or re-import",
                R.drawable.ic_upload, new Runnable() {
                    @Override
                    public void run() {
                        new ExportDialog(activity, rel, cfg.optString("name", rel),
                                new ExportDialog.Ready() {
                                    @Override
                                    public void onReady(String stagedPath,
                                                        String fileName, String mime) {
                                        shell.showNotice("Packed " + fileName
                                                + " \u2014 pick where to save it.");
                                        if (activity instanceof org.fola.folamc.MainActivity) {
                                            ((org.fola.folamc.MainActivity) activity)
                                                    .pickExportDestination(stagedPath,
                                                            fileName, mime);
                                        }
                                    }
                                }).show();
                    }
                }));
        int[] pos = new int[2];
        anchor.getLocationInWindow(pos);
        android.widget.PopupWindow popup = new android.widget.PopupWindow(menu,
                Ui.dp(activity, profile.menuWidthDp(300)),
                ViewGroup.LayoutParams.WRAP_CONTENT, true);
        popup.setBackgroundDrawable(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        popup.setOutsideTouchable(true);
        popup.showAtLocation(this, Gravity.NO_GRAVITY,
                Ui.clampPopupX(anchor, Ui.dp(activity, profile.menuWidthDp(300)),
                        Ui.dp(activity, 8)),
                pos[1] + anchor.getHeight() + Ui.dp(activity, 4));
        Motion.springIn(menu);
    }

    // ── the segmented strip + the Add-more row ──────────────────────────

    private static String tabLabel(String tab) {
        if ("mods".equals(tab)) {
            return "Mods";
        }
        if ("screenshots".equals(tab)) {
            return "Screenshots";
        }
        if ("resourcepacks".equals(tab)) {
            return "Resourcepacks";
        }
        if ("shaderpacks".equals(tab)) {
            return "Shaderpacks";
        }
        if ("world".equals(tab)) {
            return "World";
        }
        return "Console";
    }

    private static int tabIcon(String tab) {
        if ("mods".equals(tab)) {
            return R.drawable.ic_extension;
        }
        if ("screenshots".equals(tab)) {
            return R.drawable.ic_image;
        }
        if ("resourcepacks".equals(tab)) {
            return R.drawable.ic_palette;
        }
        if ("shaderpacks".equals(tab)) {
            return R.drawable.ic_auto_awesome;
        }
        if ("world".equals(tab)) {
            return R.drawable.ic_public;
        }
        return R.drawable.ic_terminal;
    }

    /**
     * The connected segmented strip (desktop d3ec430/0a2e7d1): one strip
     * of equal segments filling the row edge to edge, thin 2dp seams,
     * persistent icons, radio semantics. The fills are the desktop's: the
     * active segment wears the sage-lime primary with dark ink, the rest
     * stay dark-olive primaryContainer. Wide layouts (and any 5-tab
     * strip) use the desktop's inline icon-left-of-label anatomy; only a
     * six-tab strip on a narrow phone folds to icon-over-label so
     * "Resourcepacks" survives without scrolling.
     */
    private void paintTabs(FolaTheme.Spec theme) {
        tabStrip.removeAllViews();
        boolean inline = inlineTabs();
        for (int i = 0; i < tabs.size(); i++) {
            final int index = i;
            boolean active = index == selectedTab;
            boolean first = i == 0;
            boolean last = i == tabs.size() - 1;

            LinearLayout segment = inline
                    ? Ui.row(activity, 0) : Ui.column(activity, 0);
            segment.setGravity(Gravity.CENTER);
            int vpad = Ui.dp(activity, inline ? 12 : 7);
            segment.setPadding(inline ? Ui.dp(activity, 4) : 0, vpad,
                    inline ? Ui.dp(activity, 4) : 0, vpad);
            segment.setBackground(Ui.roundedCorners(activity,
                    active ? theme.primary : theme.primaryContainer,
                    first ? 14 : 0, last ? 14 : 0,
                    last ? 14 : 0, first ? 14 : 0));

            ImageView icon = new ImageView(activity);
            icon.setImageResource(tabIcon(tabs.get(i)));
            icon.setColorFilter(active
                    ? theme.onPrimary : theme.onPrimaryContainer);
            segment.addView(icon, new LinearLayout.LayoutParams(
                    Ui.dp(activity, 16), Ui.dp(activity, 16)));

            TextView label = Ui.text(activity, tabLabel(tabs.get(i)), inline ? 11 : 10,
                    active ? theme.onPrimary : theme.onPrimaryContainer,
                    active);
            label.setGravity(Gravity.CENTER);
            if (!inline) {
                // The folded (narrow 6-tab) anatomy wraps its label onto
                // two lines — single-line ellipsis would read "Resourcepa…"
                // in a ~58dp segment.
                label.setMaxLines(2);
            } else {
                label.setSingleLine(true);
            }
            label.setEllipsize(TextUtils.TruncateAt.END);
            LinearLayout.LayoutParams labelLp = inline
                    ? new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT)
                    : new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT);
            labelLp.leftMargin = Ui.dp(activity, inline ? 6 : 0);
            labelLp.topMargin = Ui.dp(activity, inline ? 0 : 3);
            segment.addView(label, labelLp);

            segment.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    setTab(index);
                }
            });
            Motion.press(segment);

            // The thin 2dp seam between segments rides the segment's
            // trailing margin (no seam views — a spacer child with an
            // unbounded height would defeat the row's measure).
            LinearLayout.LayoutParams segmentLp = new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            if (!last) {
                segmentLp.rightMargin = Ui.dp(activity, 2);
            }
            tabStrip.addView(segment, segmentLp);
        }
    }

    /**
     * Inline (icon left of label) whenever the row can carry it: the
     * video's desktop anatomy. A wide tablet always inlines; a phone
     * inlines the vanilla strip (5 tabs) and folds the modded 6-tab one.
     */
    private boolean inlineTabs() {
        return profile.widthDp >= DeviceProfile.BREAKPOINT_TABLET_DP
                || tabs.size() <= 5;
    }

    /**
     * The Add-more control rides its OWN row under the strip,
     * right-aligned (desktop picture 1) — the strip stays a pure section
     * nav that never reflows. World gets the direct import button (no
     * catalog category yet); mods / resourcepacks / shaderpacks open the
     * category menu; Screenshots and Console offer nothing.
     */
    private void paintAddRow(FolaTheme.Spec theme) {
        tabStripRow.removeAllViews();
        View spring = new View(activity);
        tabStripRow.addView(spring, new LinearLayout.LayoutParams(0, 1, 1f));
        String tab = tabs.get(selectedTab);
        if (!supportsAdd(tab)) {
            return;
        }
        TextView addMore = Ui.pill(activity, "Add more\u2026",
                theme.onPrimaryContainer, theme.primaryContainer);
        addMore.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 8),
                Ui.dp(activity, 14), Ui.dp(activity, 8));
        addMore.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if ("world".equals(tab)) {
                    shell.pickImport(rel, tab, true);
                } else {
                    showAddMoreMenu(v, tab);
                }
            }
        });
        tabStripRow.addView(addMore, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    /** §8: every category tab gets the Add-more menu but Screenshots and
     * Console (view/manage-only). */
    private boolean supportsAdd(String tab) {
        return !"screenshots".equals(tab) && !"console".equals(tab);
    }

    private void showAddMoreMenu(View anchor, final String tab) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout menu = Ui.column(activity, 0);
        menu.setBackground(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        int pad = Ui.dp(activity, 8);
        menu.setPadding(pad, pad, pad, pad);
        String browseLabel = "Browse";
        if ("mods".equals(tab)) {
            browseLabel = "Browse mods";
        } else if ("resourcepacks".equals(tab)) {
            browseLabel = "Browse resource packs";
        } else if ("shaderpacks".equals(tab)) {
            browseLabel = "Browse shaders";
        }
        if (!"world".equals(tab)) {
            menu.addView(menuRow(theme, browseLabel, "Jump to Discover",
                    R.drawable.ic_travel_explore, new Runnable() {
                        @Override
                        public void run() {
                            shell.browseFor(tab);
                        }
                    }));
        }
        menu.addView(menuRow(theme, "Import from file\u2026",
                "world".equals(tab)
                        ? "Pick the world's folder"
                        : "Copies in; never overwrites",
                R.drawable.ic_upload_file, new Runnable() {
                    @Override
                    public void run() {
                        shell.pickImport(rel, tab, "world".equals(tab));
                    }
                }));
        // Mods also carry the update check against their providers (the
        // fola-mods.json origin registry) — the desktop's third entry.
        if ("mods".equals(tab)) {
            menu.addView(menuRow(theme, "Check for mod updates",
                    "The providers are asked for newer files",
                    R.drawable.ic_update, new Runnable() {
                        @Override
                        public void run() {
                            new ModUpdatesDialog(activity, rel,
                                    new ModUpdatesDialog.Done() {
                                        @Override
                                        public void onDone() {
                                            reload();
                                        }
                                    }).show();
                        }
                    }));
        }
        int[] pos = new int[2];
        anchor.getLocationInWindow(pos);
        android.widget.PopupWindow popup = new android.widget.PopupWindow(menu,
                Ui.dp(activity, profile.menuWidthDp(290)),
                ViewGroup.LayoutParams.WRAP_CONTENT, true);
        popup.setBackgroundDrawable(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        popup.setOutsideTouchable(true);
        popup.showAtLocation(this, Gravity.NO_GRAVITY,
                Ui.clampPopupX(anchor, Ui.dp(activity, profile.menuWidthDp(290)),
                        Ui.dp(activity, 8)),
                pos[1] + anchor.getHeight() + Ui.dp(activity, 4));
        Motion.springIn(menu);
    }

    /** One dropdown row: glyph, title, supporting line. */
    private LinearLayout menuRow(FolaTheme.Spec theme, String label,
                                 String sub, int iconRes, final Runnable action) {
        LinearLayout row = Ui.row(activity);
        int pad = Ui.dp(activity, 10);
        row.setPadding(pad, pad, pad, pad);
        row.setBackground(Ui.ripple(activity, theme.surfaceHigh, Ui.R_ROW));
        ImageView glyph = new ImageView(activity);
        glyph.setImageResource(iconRes);
        glyph.setColorFilter(theme.onSurfaceVariant);
        row.addView(glyph, new LinearLayout.LayoutParams(
                Ui.dp(activity, 18), Ui.dp(activity, 18)));
        LinearLayout texts = Ui.column(activity, 0);
        LinearLayout.LayoutParams textsLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        textsLp.leftMargin = Ui.dp(activity, 10);
        texts.addView(Ui.text(activity, label, 14, theme.onBackground, true));
        texts.addView(Ui.text(activity, sub, 11, theme.onSurfaceVariant, false));
        row.addView(texts, textsLp);
        row.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                action.run();
            }
        });
        return row;
    }

    // ── launch / refresh ─────────────────────────────────────────────────

    /**
     * The Play flow: start the game (the engine installs any missing
     * Android runtime first, then runs the JVM in-process) and open the
     * game host activity with the session console.
     */
    private void launch() {
        final String rel = this.rel;
        shell.showNotice("Launching " + cfg.optString("name", rel) + "\u2026");
        org.fola.folamc.ui.FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                String answer;
                try {
                    answer = Launcher.gameLaunch(rel);
                } catch (Throwable t) {
                    answer = "{\"error\": \"The engine bridge is not available.\"}";
                }
                final String result = answer;
                org.fola.folamc.ui.FolaApp.get().ui(new Runnable() {
                    @Override
                    public void run() {
                        try {
                            org.json.JSONObject launch =
                                    new org.json.JSONObject(result);
                            if (launch.has("error")) {
                                shell.showNotice(launch.optString(
                                        "error", "The launch failed."));
                                return;
                            }
                        } catch (Exception ignored) {
                            // A non-JSON answer still opens the console.
                        }
                        android.content.Intent open =
                                new android.content.Intent(activity,
                                        org.fola.folamc.GameActivity.class);
                        open.putExtra(org.fola.folamc.GameActivity.EXTRA_REL, rel);
                        activity.startActivity(open);
                    }
                });
            }
        });
    }

    /** Re-paint the status chip + split button after a prepare flow. */
    public void onInstanceChanged() {
        prepared = cfg.optBoolean("prepared", true);
        if (statusChip != null) {
            paintHeader(FolaApp.get().theme());
        }
        paintSplitButton(FolaApp.get().theme());
    }

    // ── tab switching ────────────────────────────────────────────────────

    /**
     * The §6 tab switch: ~260 ms slide + fade — the pane travels 8dp from
     * the direction of travel (matching the desktop's animated swap),
     * never a hard cut.
     */
    public void setTab(int index) {
        int previous = selectedTab;
        selectedTab = Math.max(0, Math.min(index, tabs.size() - 1));
        FolaTheme.Spec theme = FolaApp.get().theme();
        paintTabs(theme);
        paintAddRow(theme);
        paintContent(theme);
        if (selectedTab != previous && !Motion.seen) {
            int direction = selectedTab > previous ? 1 : -1;
            contentArea.setTranslationX(Ui.dp(activity, -8) * direction);
            contentArea.setAlpha(0f);
            contentArea.animate().translationX(0f).alpha(1f).setDuration(260)
                    .setInterpolator(Motion.EXPRESSIVE_SPATIAL_FAST).start();
        }
    }

    /** Re-scan through the bridge (open / tab switch / import / delete). */
    public void reload() {
        FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
            @Override
            public JSONObject run() throws Exception {
                return new JSONObject(Launcher.instanceDetails(rel));
            }
        }, new FolaApp.Ui<JSONObject>() {
            @Override
            public void onUi(JSONObject payload) {
                details = payload == null ? new JSONObject() : payload;
                paintContent(FolaApp.get().theme());
            }
        });
    }

    // ── the active tab's content ─────────────────────────────────────────

    private void paintContent(FolaTheme.Spec theme) {
        contentArea.removeAllViews();
        if (details == null) {
            contentArea.addView(Ui.text(activity, "Loading\u2026",
                    13, theme.onSurfaceVariant, false), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return;
        }
        String tab = tabs.get(selectedTab);
        if ("console".equals(tab)) {
            paintConsole(theme);
            return;
        }
        JSONArray entries = details.optJSONArray(tab);
        if (entries == null || entries.length() == 0) {
            contentArea.addView(emptyState(theme, tab), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return;
        }
        for (int i = 0; i < entries.length(); i++) {
            JSONObject entry = entries.optJSONObject(i);
            if (entry != null) {
                contentArea.addView(entryRow(theme, entry, tab),
                        Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT,
                                ViewGroup.LayoutParams.WRAP_CONTENT));
            }
        }
    }

    /**
     * The category's empty state (the desktop's per-tab copy, 1:1):
     * glyph, title, body — and for categories that support adding, the
     * §8 CTA button too.
     */
    private LinearLayout emptyState(FolaTheme.Spec theme, final String tab) {
        String title;
        String body;
        if ("mods".equals(tab)) {
            title = "No mods installed";
            body = "Add .jar files, or browse mods on Discover.";
        } else if ("screenshots".equals(tab)) {
            title = "No screenshots yet";
            body = "Screenshots from this instance will appear here after you play.";
        } else if ("resourcepacks".equals(tab)) {
            title = "No resource packs installed";
            body = "Import a .zip to change the look of the game.";
        } else if ("shaderpacks".equals(tab)) {
            title = "No shader packs installed";
            body = "Import a .zip to light the game up.";
        } else {
            title = "No worlds yet";
            body = "Import a world folder \u2014 worlds also appear here after you play.";
        }
        LinearLayout card = Ui.column(activity, 0);
        card.setGravity(Gravity.CENTER_HORIZONTAL);
        card.setBackground(Ui.rounded(activity, theme.surface, Ui.R_CARD));
        int pad = Ui.dp(activity, profile.tablet ? 24 : 18);
        card.setPadding(pad, pad, pad, pad);

        ImageView glyph = new ImageView(activity);
        glyph.setImageResource(tabIcon(tab));
        glyph.setColorFilter(theme.onSurfaceFaint);
        LinearLayout.LayoutParams glyphLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 32), Ui.dp(activity, 32));
        glyphLp.gravity = Gravity.CENTER_HORIZONTAL;
        glyphLp.bottomMargin = Ui.dp(activity, 6);
        card.addView(glyph, glyphLp);
        card.addView(Ui.text(activity, title, 15, theme.onBackground, true));
        TextView bodyText = Ui.text(activity, body, 12, theme.onSurfaceVariant, false);
        bodyText.setGravity(Gravity.CENTER);
        card.addView(bodyText, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        if (supportsAdd(tab)) {
            TextView cta = Ui.pill(activity, "Add more\u2026",
                    theme.onPrimaryContainer, theme.primaryContainer);
            cta.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 8),
                    Ui.dp(activity, 14), Ui.dp(activity, 8));
            LinearLayout.LayoutParams ctaLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            ctaLp.gravity = Gravity.CENTER_HORIZONTAL;
            ctaLp.topMargin = Ui.dp(activity, 10);
            card.addView(cta, ctaLp);
            cta.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    if ("world".equals(tab)) {
                        shell.pickImport(rel, tab, true);
                    } else {
                        shell.browseFor(tab);
                    }
                }
            });
        }
        return card;
    }

    /** One content row: category glyph, name, size/type, delete. */
    private LinearLayout entryRow(final FolaTheme.Spec theme,
                                  final JSONObject entry, final String tab) {
        LinearLayout row = Ui.row(activity);
        row.setBackground(Ui.ripple(activity, theme.surface, Ui.R_ROW));
        int pad = Ui.dp(activity, profile.tablet ? 14 : 10);
        row.setPadding(pad, pad, pad, pad);

        android.widget.ImageView glyph = new android.widget.ImageView(activity);
        boolean isDir = entry.optBoolean("is_dir", false);
        glyph.setImageResource(isDir ? R.drawable.ic_folder_open : R.drawable.ic_extension);
        glyph.setColorFilter(theme.onSurfaceVariant);
        row.addView(glyph, new LinearLayout.LayoutParams(
                Ui.dp(activity, 18), Ui.dp(activity, 18)));

        LinearLayout texts = Ui.column(activity, 0);
        LinearLayout.LayoutParams textsLp = new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        textsLp.leftMargin = Ui.dp(activity, 10);
        TextView name = Ui.text(activity, entry.optString("name", ""), 14,
                theme.onBackground, false);
        // One line, clipped in the middle: a mod id keeps its head and tail.
        name.setMaxLines(1);
        name.setEllipsize(TextUtils.TruncateAt.MIDDLE);
        texts.addView(name, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        String sub = isDir ? "Folder" : Ui.humanBytes(entry.optLong("bytes", 0));
        texts.addView(Ui.text(activity, sub, 11, theme.onSurfaceFaint, false));
        row.addView(texts, textsLp);

        // The manage half of view/manage: every category deletes (the
        // desktop's rule — Console alone manages nothing).
        row.addView(Ui.iconButton(activity, R.drawable.ic_close,
                theme.onSurfaceVariant, "Delete " + entry.optString("name", ""),
                new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                            @Override
                            public String run() throws Exception {
                                return Launcher.instanceDeleteEntry(rel, tab,
                                        entry.optString("name", ""));
                            }
                        }, new FolaApp.Ui<String>() {
                            @Override
                            public void onUi(String raw) {
                                shell.showNotice(raw);
                                reload();
                            }
                        });
                    }
                }), new LinearLayout.LayoutParams(
                Ui.dp(activity, 40), Ui.dp(activity, 40)));
        return row;
    }

    // ── the Console tab ──────────────────────────────────────────────────

    /** The console snapshot this view last loaded (null/empty = none —
     * the bridge answers {"console": null} when there is no log). */
    private JSONObject consoleSnapshot() {
        JSONObject console = details == null
                ? null : details.optJSONObject("console");
        return console != null && console.length() > 0 ? console : null;
    }

    private java.util.ArrayList<String> consoleLines() {
        java.util.ArrayList<String> out = new java.util.ArrayList<String>();
        JSONObject console = consoleSnapshot();
        JSONArray lines = console == null ? null : console.optJSONArray("lines");
        if (lines != null) {
            for (int i = 0; i < lines.length(); i++) {
                out.add(lines.optString(i, ""));
            }
        }
        return out;
    }

    /** The header title, the desktop's exact format. */
    private String consoleTitle() {
        JSONObject console = consoleSnapshot();
        String name = cfg.optString("name", rel);
        if (console == null) {
            return "No console output yet";
        }
        return "latest.log \u2014 last " + linesCount() + " lines of "
                + name + " (" + Ui.humanBytes(console.optLong("bytes", 0)) + ")";
    }

    private int linesCount() {
        JSONObject console = consoleSnapshot();
        JSONArray lines = console == null ? null : console.optJSONArray("lines");
        return lines == null ? 0 : lines.length();
    }

    /**
     * One console line wrapped for display: tokens longer than 96 chars
     * (paths, classpaths) get a zero-width space every 96 characters —
     * the Unicode line breaker treats U+200B as a wrap opportunity, so
     * the card keeps its width and the path folds. Copy writes the RAW
     * lines, never this display form (the desktop's rule, 1:1).
     */
    static String wrapConsoleLine(String line) {
        if (line == null) {
            return "";
        }
        StringBuilder out = new StringBuilder(line.length() + 8);
        int tokenStart = -1;
        int lastFlush = 0;
        for (int i = 0; i <= line.length(); i++) {
            char ch = i < line.length() ? line.charAt(i) : ' ';
            boolean white = i == line.length() || ch == ' '
                    || ch == '\t' || ch == '\r' || ch == '\n';
            if (white) {
                if (tokenStart >= 0) {
                    if (i - tokenStart > CONSOLE_TOKEN_CHUNK) {
                        out.append(line, lastFlush, tokenStart);
                        int emitted = 0;
                        for (int j = tokenStart; j < i; j++) {
                            out.append(line.charAt(j));
                            emitted++;
                            if (emitted % CONSOLE_TOKEN_CHUNK == 0) {
                                out.append('\u200B');
                            }
                        }
                        lastFlush = i;
                    }
                    tokenStart = -1;
                }
            } else if (tokenStart < 0) {
                tokenStart = i;
            }
        }
        out.append(line, lastFlush, line.length());
        return out.toString();
    }

    /** The console Copy button: RAW lines to the clipboard, then the
     * check + "Copied" receipt for 1.6 s (the desktop's receipt). A
     * pill with the glyph + label, tonal like the desktop's. */
    private LinearLayout consoleCopyButton(FolaTheme.Spec theme,
                                            final String rawText) {
        final boolean copied = System.currentTimeMillis() - copiedAtMs < 1600L;
        LinearLayout button = Ui.row(activity);
        button.setBackground(Ui.ripple(activity, copied
                ? theme.secondaryContainer : theme.surfaceHigh, 20));
        button.setPadding(Ui.dp(activity, 12), Ui.dp(activity, 8),
                Ui.dp(activity, 12), Ui.dp(activity, 8));
        ImageView mark = new ImageView(activity);
        mark.setImageResource(copied ? R.drawable.ic_check_circle
                : R.drawable.ic_content_copy);
        mark.setColorFilter(copied ? theme.onSecondaryContainer
                : theme.onSurfaceVariant);
        button.addView(mark, new LinearLayout.LayoutParams(
                Ui.dp(activity, 16), Ui.dp(activity, 16)));
        TextView label = Ui.text(activity, copied ? "Copied" : "Copy",
                12, copied ? theme.onSecondaryContainer : theme.onSurfaceVariant,
                false);
        LinearLayout.LayoutParams labelLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        labelLp.leftMargin = Ui.dp(activity, 6);
        button.addView(label, labelLp);
        button.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                copiedAtMs = System.currentTimeMillis();
                try {
                    android.content.ClipboardManager clipboard =
                            (android.content.ClipboardManager) activity
                                    .getSystemService(android.content.Context.CLIPBOARD_SERVICE);
                    if (clipboard != null) {
                        clipboard.setPrimaryClip(android.content.ClipData
                                .newPlainText("console", rawText));
                    }
                } catch (Throwable ignored) {
                    // The receipt still shows; the harness has no clipboard.
                }
                FolaTheme.Spec now = FolaApp.get().theme();
                paintContent(now);
            }
        });
        return button;
    }

    /** The fullscreen toggle glyph pair (the catalog-safe pair). */
    private View consoleFullscreenButton(FolaTheme.Spec theme, final boolean fullscreen) {
        return Ui.iconButton(activity,
                fullscreen ? R.drawable.ic_close_fullscreen
                        : R.drawable.ic_open_in_full,
                theme.onSurfaceVariant,
                fullscreen ? "Exit fullscreen" : "Fullscreen console",
                new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        if (fullscreen) {
                            shell.closeConsoleFullscreen();
                        } else {
                            shell.openConsoleFullscreen(InstanceDetailsView.this);
                        }
                    }
                });
    }

    /**
     * The Console tab: the header (terminal glyph, the truncated title,
     * Copy, the fullscreen toggle) and the log card — monospace, folded
     * lines, stretching to the bottom of the pane and scrolling inside
     * itself (no dead band under the log).
     */
    private void paintConsole(FolaTheme.Spec theme) {
        JSONObject console = consoleSnapshot();
        if (console == null) {
            contentArea.addView(emptyConsole(theme), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return;
        }

        LinearLayout consoleBlock = Ui.column(activity, 0);

        // The header row.
        LinearLayout head = Ui.row(activity);
        ImageView glyph = new ImageView(activity);
        glyph.setImageResource(R.drawable.ic_terminal);
        glyph.setColorFilter(theme.onSurfaceVariant);
        head.addView(glyph, new LinearLayout.LayoutParams(
                Ui.dp(activity, 16), Ui.dp(activity, 16)));
        TextView title = Ui.text(activity, consoleTitle(), 12,
                theme.onSurfaceVariant, true);
        LinearLayout.LayoutParams titleLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        titleLp.leftMargin = Ui.dp(activity, 8);
        title.setMaxLines(1);
        title.setEllipsize(TextUtils.TruncateAt.END);
        head.addView(title, titleLp);
        head.addView(consoleCopyButton(theme, rawConsoleText()));
        View fullscreen = consoleFullscreenButton(theme, false);
        LinearLayout.LayoutParams fullLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 44), Ui.dp(activity, 44));
        fullLp.leftMargin = Ui.dp(activity, 4);
        head.addView(fullscreen, fullLp);
        consoleBlock.addView(head, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The log card: grows to the bottom of the pane, scrolls inside.
        LinearLayout card = Ui.column(activity, 0);
        card.setBackground(Ui.rounded(activity, theme.surfaceHigh, 16));
        int pad = Ui.dp(activity, profile.tablet ? 18 : 14);
        card.setPadding(pad, pad, pad, pad);
        TextView log = Ui.text(activity, "", 11, theme.onSurfaceVariant, false);
        log.setTypeface(Typeface.MONOSPACE);
        setConsoleLines(log, theme);
        card.addView(log, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        int cardHeight = profile.extended ? 360 : profile.tablet ? 320 : 300;
        LinearLayout.LayoutParams cardLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, cardHeight));
        Ui.margins(cardLp, activity, 0, 8, 0, 0);
        consoleBlock.addView(card, cardLp);
        stretchConsoleCard(consoleBlock, card);

        contentArea.addView(consoleBlock, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    /** The console empty state (still full-card, desktop copy). */
    private LinearLayout emptyConsole(FolaTheme.Spec theme) {
        LinearLayout card = Ui.column(activity, 0);
        card.setGravity(Gravity.CENTER_HORIZONTAL);
        card.setBackground(Ui.rounded(activity, theme.surface, Ui.R_CARD));
        int pad = Ui.dp(activity, profile.tablet ? 24 : 18);
        card.setPadding(pad, pad, pad, pad);
        ImageView glyph = new ImageView(activity);
        glyph.setImageResource(R.drawable.ic_terminal);
        glyph.setColorFilter(theme.onSurfaceFaint);
        LinearLayout.LayoutParams glyphLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 32), Ui.dp(activity, 32));
        glyphLp.gravity = Gravity.CENTER_HORIZONTAL;
        glyphLp.bottomMargin = Ui.dp(activity, 6);
        card.addView(glyph, glyphLp);
        card.addView(Ui.text(activity, "No console output yet",
                15, theme.onBackground, true));
        TextView body = Ui.text(activity,
                "This instance has no log \u2014 its own output will appear here after it runs.",
                12, theme.onSurfaceVariant, false);
        body.setGravity(Gravity.CENTER);
        card.addView(body, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return card;
    }

    /** The RAW console text (no ZWSP) — what Copy writes. */
    private String rawConsoleText() {
        StringBuilder builder = new StringBuilder();
        java.util.ArrayList<String> lines = consoleLines();
        for (int i = 0; i < lines.size(); i++) {
            if (i > 0) {
                builder.append('\n');
            }
            builder.append(lines.get(i));
        }
        return builder.toString();
    }

    /**
     * Paint the folded lines into the log view with the desktop's console
     * coloring (console_lines_live): a line that starts with the launcher
     * marker wears the primary color, everything else stays
     * onSurfaceVariant. The ZWSP fold points ride along untouched.
     */
    private void setConsoleLines(TextView log, FolaTheme.Spec theme) {
        SpannableStringBuilder builder = new SpannableStringBuilder();
        java.util.ArrayList<String> lines = consoleLines();
        for (int i = 0; i < lines.size(); i++) {
            if (i > 0) {
                builder.append('\n');
            }
            String line = wrapConsoleLine(lines.get(i));
            int start = builder.length();
            builder.append(line);
            int color = line.startsWith("[FolaMC]")
                    ? theme.primary : theme.onSurfaceVariant;
            builder.setSpan(new android.text.style.ForegroundColorSpan(color),
                    start, builder.length(),
                    SpannableStringBuilder.SPAN_EXCLUSIVE_EXCLUSIVE);
        }
        log.setText(builder);
    }

    /**
     * The console card owns the rest of the viewport once laid out: its
     * height becomes (the scroller's height less the card's top offset),
     * so the card never ends in a dead band and always scrolls inside
     * itself — the desktop's full-height log card on a phone surface.
     */
    private void stretchConsoleCard(final LinearLayout block, final LinearLayout card) {
        card.post(new Runnable() {
            @Override
            public void run() {
                if (scroller == null || scroller.getHeight() <= 0) {
                    return;
                }
                // The card's offset inside the scroller's content: walk
                // every parent up to the scroller (its own getTop() is
                // relative to the console block, not to the content).
                int topInViewport = 0;
                for (View v = card; v != null && v != scroller;
                        v = v.getParent() instanceof View ? (View) v.getParent() : null) {
                    topInViewport += v.getTop();
                }
                topInViewport -= scroller.getScrollY();
                int available = scroller.getHeight()
                        - scroller.getPaddingBottom() - topInViewport;
                int height = Math.max(available, Ui.dp(activity, 240));
                if (card.getHeight() != height || card.getLayoutParams().height != height) {
                    ViewGroup.LayoutParams lp = card.getLayoutParams();
                    lp.height = height;
                    card.setLayoutParams(lp);
                }
            }
        });
    }

    // ── the fullscreen console (its own UI) ──────────────────────────────

    /**
     * The fullscreen console page (the desktop's render_console_fullscreen):
     * the console opened as ITS OWN UI — while it is mounted the shell's
     * topbar / nav sit behind it and nothing there can be clicked or
     * scrolled. One header (terminal glyph, the title, Copy, the exit
     * toggle) and the log card below with no max height — the card
     * fills the window and scrolls inside itself.
     */
    public View buildConsoleFullscreen() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        FrameLayout layer = new FrameLayout(activity);
        layer.setBackgroundColor(theme.background);

        LinearLayout column = Ui.column(activity, 0);
        int hpad = Ui.dp(activity, profile.screenSidePaddingDp(20));
        int vpad = Ui.dp(activity, profile.tablet ? 24 : 16);
        // Its own UI over the whole window: every side touches the glass.
        SafeInsets.pad(column, hpad, vpad, hpad, vpad,
                SafeInsets.TOP | SafeInsets.BOTTOM | SafeInsets.SIDES);

        // The header.
        LinearLayout head = Ui.row(activity);
        ImageView glyph = new ImageView(activity);
        glyph.setImageResource(R.drawable.ic_terminal);
        glyph.setColorFilter(theme.onSurfaceVariant);
        head.addView(glyph, new LinearLayout.LayoutParams(
                Ui.dp(activity, 20), Ui.dp(activity, 20)));
        TextView title = Ui.text(activity, consoleTitle(), 16,
                theme.onBackground, true);
        LinearLayout.LayoutParams titleLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        titleLp.leftMargin = Ui.dp(activity, 12);
        title.setMaxLines(1);
        title.setEllipsize(TextUtils.TruncateAt.END);
        head.addView(title, titleLp);
        head.addView(consoleCopyButton(theme, rawConsoleText()));
        View exit = consoleFullscreenButton(theme, true);
        LinearLayout.LayoutParams exitLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 44), Ui.dp(activity, 44));
        exitLp.leftMargin = Ui.dp(activity, 4);
        head.addView(exit, exitLp);
        column.addView(head, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The card: no max height — it fills the window.
        ScrollView cardScroll = new ScrollView(activity);
        LinearLayout card = Ui.column(activity, 0);
        card.setBackground(Ui.rounded(activity, theme.surfaceHigh, 16));
        int pad = Ui.dp(activity, profile.tablet ? 20 : 16);
        card.setPadding(pad, pad, pad, pad);
        TextView log = Ui.text(activity, "", 11, theme.onSurfaceVariant, false);
        log.setTypeface(Typeface.MONOSPACE);
        setConsoleLines(log, theme);
        card.addView(log, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        cardScroll.addView(card, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        LinearLayout.LayoutParams cardLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, 0);
        cardLp.weight = 1f;
        Ui.margins(cardLp, activity, 0, 14, 0, 0);
        column.addView(cardScroll, cardLp);

        layer.addView(column, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        return layer;
    }
}
