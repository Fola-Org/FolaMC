package org.fola.folamc.ui;

import android.app.Activity;
import android.graphics.Typeface;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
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
 * The instance details view (desktop plan §6–§8): the header with the
 * icon, name, loader · game version, group and the Ready / Not prepared
 * chip, the primary action — Prepare while unprepared, Play once
 * prepared (the launch pipeline lands with the engine, so it reports
 * that instead of pretending) — the type-specific content tabs, the
 * recycled entry list with per-entry delete, the "Add more…" menus
 * (category-aware Browse + Import from file…; Screenshots and Console
 * are view/manage-only), and the Console tail of this instance's own
 * {@code minecraft/logs/latest.log}. Tab switches get the subtle ~260 ms
 * content fade; listings are cached in this view and re-scanned on open,
 * tab switch, import and delete — never per frame.
 */
public final class InstanceDetailsView extends FrameLayout {

    private final Activity activity;
    private final MainView shell;
    private final Runnable onBack;
    private final String rel;
    private final JSONObject cfg;

    private LinearLayout header;
    private LinearLayout primaryRow;
    private TextView statusChip;
    private TextView primaryButton;
    private LinearLayout tabShelf;
    private LinearLayout contentArea;
    private TextView metaLine;

    private final java.util.ArrayList<String> tabs =
            new java.util.ArrayList<String>();
    private int selectedTab;
    private JSONObject details;   // the instanceDetails(rel) payload
    private boolean prepared;

    public InstanceDetailsView(Activity activity, MainView shell,
                               JSONObject tile, Runnable onBack) {
        super(activity);
        this.activity = activity;
        this.shell = shell;
        this.onBack = onBack;
        this.cfg = tile.optJSONObject("cfg") == null
                ? new JSONObject() : tile.optJSONObject("cfg");
        this.rel = tile.optString("rel", "");
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        prepared = cfg.optBoolean("prepared", true);
        buildTabs();
        build();
        reload();
    }

    /** The §7 tab set — the desktop's detail_tabs exactly: Vanilla shows
     * Mods / Screenshots / Resourcepacks / World / Console (the old
     * combined Content overview is gone); every other loader adds
     * Shaderpacks after Resourcepacks. */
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
        int hpad = Ui.dp(activity, 20);
        column.setPadding(hpad, Ui.dp(activity, 14), hpad, Ui.dp(activity, 88));

        // ── header: back, icon, name + meta, status chip ────────────────
        header = Ui.row(activity);
        column.addView(header, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        paintHeader(theme);

        // The primary action lives on its own row under the header (§6).
        primaryRow = Ui.column(activity, 0);
        column.addView(primaryRow, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        paintPrimary(theme);

        // ── tab shelf ─────────────────────────────────────────────────────
        tabShelf = Ui.row(activity);
        LinearLayout.LayoutParams shelfLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(shelfLp, activity, 0, 14, 0, 8);
        HorizontalScrollView shelfScroll = new HorizontalScrollView(activity);
        shelfScroll.setHorizontalScrollBarEnabled(false);
        shelfScroll.addView(tabShelf, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        column.addView(shelfScroll, shelfLp);
        paintTabs(theme);

        // ── content ────────────────────────────────────────────────────────
        contentArea = Ui.column(activity, 0);
        column.addView(contentArea, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        android.widget.ScrollView scroll = new android.widget.ScrollView(activity);
        scroll.addView(column, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        addView(scroll, new FrameLayout.LayoutParams(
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
        // Single-line + ellipsize: the status chip and the Edit action
        // ride the same row, so a long name must yield, not push them off.
        android.text.TextUtils.TruncateAt ellipsize =
                android.text.TextUtils.TruncateAt.END;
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
        header.addView(statusChip, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The customise action (desktop: the Edit split button) — the
        // dropdown carries Customise + Export.
        TextView edit = Ui.pill(activity, "Edit",
                theme.onSecondaryContainer, theme.secondaryContainer);
        edit.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 8),
                Ui.dp(activity, 14), Ui.dp(activity, 8));
        LinearLayout.LayoutParams editLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        editLp.leftMargin = Ui.dp(activity, 8);
        header.addView(edit, editLp);
        edit.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showEditMenu(v);
            }
        });
        paintPrimary(theme);
    }

    private String meta() {
        String group = rel.contains("/")
                ? rel.substring(0, rel.lastIndexOf('/')) : "";
        return cfg.optString("loader", "Vanilla") + " \u00B7 "
                + cfg.optString("game_version", "")
                + (group.isEmpty() ? " \u00B7 No group" : " \u00B7 " + group);
    }

    /** Prepare while unprepared; Play runs the mobile engine's flow. */
    private void paintPrimary(FolaTheme.Spec theme) {
        if (primaryRow == null) {
            return;
        }
        primaryRow.removeAllViews();
        primaryButton = ModeSelectView.pillButton(activity,
                prepared ? "Play" : "Prepare",
                theme.primary, theme.onPrimary, 24);
        primaryRow.addView(primaryButton, new LinearLayout.LayoutParams(
                Ui.dp(activity, 170), Ui.dp(activity, 44)));
        primaryButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (prepared) {
                    launch();
                } else {
                    shell.prepareInstance(rel, cfg);
                }
            }
        });
    }

    /**
     * The Play flow: start the game (the engine installs any missing
     * Android runtime first, then runs the JVM in-process) and open the
     * game host activity with the session console.
     */
    private void launch() {
        final String rel = this.rel;
        shell.showNotice("Launching " + cfg.optString("name", rel) + "…");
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

    /** Re-paint the status chip + primary action after a prepare flow. */
    public void onInstanceChanged() {
        prepared = cfg.optBoolean("prepared", true);
        paintHeader(FolaApp.get().theme());
        paintPrimary(FolaApp.get().theme());
    }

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

    private void paintTabs(FolaTheme.Spec theme) {
        tabShelf.removeAllViews();
        for (int i = 0; i < tabs.size(); i++) {
            final int index = i;
            boolean active = index == selectedTab;
            TextView chip = Ui.pill(activity, tabLabel(tabs.get(i)),
                    active ? theme.onSecondaryContainer : theme.onSurfaceVariant,
                    active ? theme.secondaryContainer : theme.surface);
            chip.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 8),
                    Ui.dp(activity, 14), Ui.dp(activity, 8));
            chip.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    setTab(index);
                }
            });
            tabShelf.addView(chip, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            View gap = new View(activity);
            tabShelf.addView(gap, new LinearLayout.LayoutParams(Ui.dp(activity, 8), 1));
        }

        // The Add more… action (§8) rides the shelf's right edge.
        View spring = new View(activity);
        tabShelf.addView(spring, new LinearLayout.LayoutParams(0, 1, 1f));
        String tab = tabs.get(selectedTab);
        if (supportsAdd(tab)) {
            TextView addMore = Ui.pill(activity, "Add more\u2026",
                    theme.onPrimaryContainer, theme.primaryContainer);
            addMore.setPadding(Ui.dp(activity, 12), Ui.dp(activity, 8),
                    Ui.dp(activity, 12), Ui.dp(activity, 8));
            addMore.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    showAddMoreMenu(v, tab);
                }
            });
            tabShelf.addView(addMore, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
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
        if ("mods".equals(tab) || "resourcepacks".equals(tab) || "shaderpacks".equals(tab)) {
            menu.addView(menuRow(theme, "Browse", "Jump to Discover", new Runnable() {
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
                new Runnable() {
                    @Override
                    public void run() {
                        shell.pickImport(rel, tab, "world".equals(tab));
                    }
                }));
        // Mods also carry the update check against their providers (the
        // fola-mods.json origin registry) — the desktop's third entry.
        if ("mods".equals(tab)) {
            menu.addView(menuRow(theme, "Check for mod updates",
                    "The providers are asked for newer files", new Runnable() {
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
                Ui.dp(activity, 280), ViewGroup.LayoutParams.WRAP_CONTENT, true);
        popup.setBackgroundDrawable(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        popup.setOutsideTouchable(true);
        popup.showAtLocation(this, Gravity.NO_GRAVITY,
                Math.max(pos[0] - Ui.dp(activity, 200), Ui.dp(activity, 8)),
                pos[1] + anchor.getHeight() + Ui.dp(activity, 4));
        Motion.springIn(menu);
    }

    /** The Edit dropdown: Customise instance + Export instance… (the
     * desktop's edit_menu, entry for entry). */
    private void showEditMenu(View anchor) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout menu = Ui.column(activity, 0);
        menu.setBackground(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        int pad = Ui.dp(activity, 8);
        menu.setPadding(pad, pad, pad, pad);
        menu.addView(menuRow(theme, "Customise instance",
                "Icon, name, jar, index, LWJGL, log, modloader",
                new Runnable() {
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
                "Pack the content to share or re-import", new Runnable() {
                    @Override
                    public void run() {
                        new ExportDialog(activity, rel, cfg.optString("name", rel),
                                new ExportDialog.Ready() {
                                    @Override
                                    public void onReady(String stagedPath,
                                                        String fileName, String mime) {
                                        shell.showNotice("Packed " + fileName + " \u2014 pick where to save it.");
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
                Ui.dp(activity, 300), ViewGroup.LayoutParams.WRAP_CONTENT, true);
        popup.setBackgroundDrawable(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        popup.setOutsideTouchable(true);
        popup.showAtLocation(this, Gravity.NO_GRAVITY,
                Math.max(pos[0] - Ui.dp(activity, 220), Ui.dp(activity, 8)),
                pos[1] + anchor.getHeight() + Ui.dp(activity, 4));
        Motion.springIn(menu);
    }

    private LinearLayout menuRow(FolaTheme.Spec theme, String label,
                                 String sub, final Runnable action) {
        LinearLayout row = Ui.row(activity);
        int pad = Ui.dp(activity, 10);
        row.setPadding(pad, pad, pad, pad);
        row.setBackground(Ui.ripple(activity, theme.surfaceHigh, Ui.R_ROW));
        LinearLayout texts = Ui.column(activity, 0);
        texts.addView(Ui.text(activity, label, 14, theme.onBackground, true));
        texts.addView(Ui.text(activity, sub, 11, theme.onSurfaceVariant, false));
        row.addView(texts, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        row.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                action.run();
            }
        });
        return row;
    }

    /** The §6 tab switch: ~260 ms content fade, no full re-entrance. */
    public void setTab(int index) {
        selectedTab = Math.max(0, Math.min(index, tabs.size() - 1));
        paintTabs(FolaApp.get().theme());
        paintContent(FolaApp.get().theme());
        contentArea.setAlpha(0f);
        contentArea.animate().alpha(1f).setDuration(260)
                .setInterpolator(Motion.STANDARD_SPATIAL).start();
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
            contentArea.addView(Ui.text(activity,
                    "Nothing here yet \u2014 Add more\u2026 copies content in.",
                    13, theme.onSurfaceVariant, false), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return;
        }
        for (int i = 0; i < entries.length(); i++) {
            JSONObject entry = entries.optJSONObject(i);
            if (entry != null) {
                contentArea.addView(entryRow(theme, entry, tab));
            }
        }
    }

    /** One content row: category glyph, name, size/type, delete. */
    private LinearLayout entryRow(final FolaTheme.Spec theme,
                                  final JSONObject entry, final String tab) {
        LinearLayout row = Ui.row(activity);
        row.setBackground(Ui.ripple(activity, theme.surface, Ui.R_ROW));
        int pad = Ui.dp(activity, 10);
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
        texts.addView(Ui.text(activity, entry.optString("name", ""), 14,
                theme.onBackground, false));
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

    /** The Console tab: this instance's own latest.log tail, monospace. */
    private void paintConsole(FolaTheme.Spec theme) {
        JSONObject console = details.optJSONObject("console");
        if (console == null || console.isNull("console")) {
            contentArea.addView(Ui.text(activity,
                    "No log yet \u2014 the console fills once this instance runs.",
                    13, theme.onSurfaceVariant, false), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return;
        }
        long bytes = console.optLong("bytes", 0);
        contentArea.addView(Ui.text(activity,
                "latest.log \u00B7 " + Ui.humanBytes(bytes) + " \u00B7 newest first",
                12, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        TextView log = Ui.text(activity, "", 11, theme.onSurfaceVariant, false);
        log.setTypeface(Typeface.MONOSPACE);
        StringBuilder builder = new StringBuilder();
        JSONArray lines = console.optJSONArray("lines");
        if (lines != null) {
            for (int i = 0; i < lines.length(); i++) {
                builder.append(lines.optString(i, "")).append('\n');
            }
        }
        log.setText(builder.toString());
        LinearLayout.LayoutParams logLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(logLp, activity, 0, 8, 0, 0);
        contentArea.addView(log, logLp);
    }
}
