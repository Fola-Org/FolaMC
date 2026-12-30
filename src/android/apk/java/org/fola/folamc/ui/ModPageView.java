package org.fola.folamc.ui;

import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.json.JSONArray;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;

/**
 * The mod page — the Android body of the desktop's modpage.rs: the
 * project header (icon / author / tags / stats), the three pickers
 * (Minecraft version, loader, file), and the install-into-instance list
 * (only the instances whose loader + game version match the pick).
 *
 * Opened from the Discover tab's Install button for everything except
 * modpacks (they keep the create-instance flow, exactly like the
 * desktop). The file fetch runs on a worker thread; every state —
 * loading, error, busy installing — renders inline like the desktop's
 * status lines.
 */
public final class ModPageView extends FrameLayout {

    private final Activity activity;
    private final MainView shell;
    private final JSONObject item;
    private DeviceProfile profile;

    /** The provider's file list (newest first) + the picker option sets. */
    private final List<JSONObject> files = new ArrayList<JSONObject>();
    private final List<String> gameVersions = new ArrayList<String>();
    private final List<String> loaders = new ArrayList<String>();

    private int pickedVersion;
    private int pickedLoader;
    private int pickedFile;

    /** The instance tiles the install list picks from. */
    private final List<JSONObject> tiles = new ArrayList<JSONObject>();

    private LinearLayout body;
    private LinearLayout pickersRow;
    private LinearLayout fileDetailSlot;
    private LinearLayout installSlot;
    private TextView busyLine;

    /** A monotonically increasing fetch generation (stale answers drop). */
    private int generation;
    private String lastError;
    private boolean loaded;
    private String busyText = "";

    public ModPageView(Activity activity, MainView shell, JSONObject item) {
        this(activity, shell, item, DeviceProfile.of(activity.getResources()));
    }

    public ModPageView(Activity activity, MainView shell, JSONObject item,
                       DeviceProfile profile) {
        super(activity);
        this.activity = activity;
        this.shell = shell;
        this.item = item;
        this.profile = profile != null ? profile : DeviceProfile.of(activity.getResources());
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        build();
        fetchFiles();
        fetchInstances();
    }

    /**
     * Re-flow the page padding and loaded picker/install state on rotation or
     * fold without refetching the provider files.
     */
    public void applyProfile(DeviceProfile newProfile) {
        if (newProfile == null) {
            return;
        }
        this.profile = newProfile;
        removeAllViews();
        build();
        if (loaded) {
            paintPickers();
            paintInstall();
        }
        if (lastError != null) {
            paintError(lastError);
        }
        setBusy(busyText);
    }

    private void setBusy(String text) {
        busyText = text == null ? "" : text;
        if (busyLine != null) {
            busyLine.setText(busyText);
        }
    }

    // ----------------------------------------------------------------
    // The static chrome

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        setBackgroundColor(theme.background);

        LinearLayout column = Ui.column(activity, 0);

        // The top bar: back + the page title.
        LinearLayout topbar = Ui.row(activity, 0);
        topbar.setBackground(Ui.rounded(activity, theme.background, 0));
        SafeInsets.pad(topbar, 0, 0, 0, 0, SafeInsets.TOP | SafeInsets.SIDES);
        topbar.addView(Ui.iconButton(activity, R.drawable.ic_arrow_back,
                theme.onBackground, "Back", new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        shell.closeModPage();
                    }
                }), new LinearLayout.LayoutParams(
                        Ui.dp(activity, 48), Ui.dp(activity, 48)));
        topbar.addView(Ui.text(activity, "Mod page", 20, theme.onBackground, true),
                new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT));
        column.addView(topbar, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        ScrollView scroll = new ScrollView(activity);
        scroll.setFillViewport(true);
        body = Ui.column(activity, 0);
        int pad = Ui.dp(activity, profile.screenSidePaddingDp(24));
        SafeInsets.pad(body, pad, Ui.dp(activity, 4), pad, Ui.dp(activity, 24),
                SafeInsets.BOTTOM | SafeInsets.SIDES);
        scroll.addView(body, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        column.addView(scroll, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        addView(column, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        buildHeader();
        // The three pickers scroll sideways as one row instead of
        // overflowing the page.
        pickersRow = Ui.row(activity, 0);
        body.addView(Ui.chipsScroll(activity, pickersRow), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        fileDetailSlot = Ui.column(activity, 0);
        body.addView(fileDetailSlot, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        installSlot = Ui.column(activity, 0);
        body.addView(installSlot, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        busyLine = Ui.text(activity, busyText, 13, theme.onSurfaceVariant, false);
        body.addView(busyLine, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The loading state until the provider answers.
        LinearLayout loading = Ui.row(activity, 0);
        TextView dots = Ui.text(activity, "Loading versions from the provider\u2026",
                14, theme.onSurfaceVariant, false);
        dots.setPadding(0, Ui.dp(activity, 8), 0, Ui.dp(activity, 8));
        loading.addView(dots, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        installSlot.addView(loading, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        Motion.screenIn(this, true);
    }

    /** The project header: icon / title / author / tags / stats. */
    private void buildHeader() {
        final FolaTheme.Spec theme = FolaApp.get().theme();

        LinearLayout header = Ui.row(activity, 0);

        final ImageView icon = new ImageView(activity);
        icon.setScaleType(ImageView.ScaleType.CENTER_CROP);
        icon.setBackground(Ui.rounded(activity, theme.surfaceHighest, 20));
        int iconSize = Ui.dp(activity, 72);
        header.addView(icon, new LinearLayout.LayoutParams(iconSize, iconSize));
        icon.setImageResource(R.drawable.ic_extension);
        icon.setColorFilter(theme.onSurfaceVariant);
        loadIcon(icon, item.optString("icon_url", ""));

        LinearLayout middle = Ui.column(activity, 0);
        TextView title = Ui.text(activity, item.optString("title", ""),
                20, theme.onBackground, true);
        title.setMaxLines(2);
        title.setEllipsize(TextUtils.TruncateAt.END);
        middle.addView(title, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        middle.addView(Ui.text(activity, "by " + item.optString("author", ""),
                13, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // Tags (up to six, like the desktop).
        HorizontalScrollView tagsScroll = new HorizontalScrollView(activity);
        tagsScroll.setHorizontalScrollBarEnabled(false);
        LinearLayout tags = Ui.row(activity, 0);
        JSONArray categories = item.optJSONArray("categories");
        if (categories != null) {
            for (int i = 0; i < categories.length() && i < 6; i++) {
                String tag = categories.optString(i, "");
                if (tag == null || tag.isEmpty()) {
                    continue;
                }
                LinearLayout.LayoutParams tagLp = new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT);
                tagLp.rightMargin = Ui.dp(activity, 6);
                tags.addView(Ui.pill(activity, tag,
                        theme.onSecondaryContainer, theme.secondaryContainer), tagLp);
            }
        }
        tagsScroll.addView(tags, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        LinearLayout.LayoutParams tagsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        tagsLp.topMargin = Ui.dp(activity, 6);
        middle.addView(tagsScroll, tagsLp);

        // The stats line: downloads · follows · updated · source.
        String updated = Ui.relativeTime(item.optString("updated_at", ""));
        String stats = Ui.formatCount(item.optLong("downloads")) + " downloads"
                + (item.optLong("follows") > 0
                        ? " \u00B7 " + Ui.formatCount(item.optLong("follows")) + " follows"
                        : "")
                + (!updated.isEmpty() ? " \u00B7 updated " + updated : "")
                + " \u00B7 " + item.optString("source", "");
        TextView statsView = Ui.text(activity, stats, 11, theme.onSurfaceFaint, false);
        LinearLayout.LayoutParams statsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        statsLp.topMargin = Ui.dp(activity, 6);
        middle.addView(statsView, statsLp);

        header.addView(middle, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        LinearLayout.LayoutParams headerLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        headerLp.bottomMargin = Ui.dp(activity, 16);
        body.addView(header, headerLp);

        // The description under the header.
        String description = item.optString("description", "");
        if (!description.isEmpty()) {
            TextView desc = Ui.text(activity, description, 13, theme.onSurfaceVariant, false);
            desc.setLineSpacing(Ui.dp(activity, 2), 1f);
            body.addView(desc, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
    }

    // ----------------------------------------------------------------
    // The provider file list

    private void fetchFiles() {
        final int myGeneration = ++generation;
        final String source = item.optString("source", "Modrinth");
        final String id = item.optString("id", "");
        FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
            @Override
            public JSONObject run() throws Exception {
                return new JSONObject(Launcher.modFiles(source, id));
            }
        }, new FolaApp.Ui<JSONObject>() {
            @Override
            public void onUi(JSONObject result) {
                if (myGeneration != generation || result == null) {
                    return;
                }
                String error = result.optString("error", "");
                if (!error.isEmpty()) {
                    paintError(error);
                    return;
                }
                files.clear();
                JSONArray list = result.optJSONArray("files");
                if (list != null) {
                    for (int i = 0; i < list.length(); i++) {
                        JSONObject file = list.optJSONObject(i);
                        if (file != null) {
                            files.add(file);
                        }
                    }
                }
                gameVersions.clear();
                JSONArray versions = result.optJSONArray("game_versions");
                if (versions != null) {
                    for (int i = 0; i < versions.length(); i++) {
                        gameVersions.add(versions.optString(i, ""));
                    }
                }
                loaders.clear();
                JSONArray loaderList = result.optJSONArray("loaders");
                if (loaderList != null) {
                    for (int i = 0; i < loaderList.length(); i++) {
                        loaders.add(loaderList.optString(i, ""));
                    }
                }
                lastError = null;
                loaded = true;
                applyDefaults();
                paintPickers();
                paintInstall();
            }
        });
    }

    private void fetchInstances() {
        FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
            @Override
            public JSONObject run() throws Exception {
                return new JSONObject(Launcher.instancesListTiles());
            }
        }, new FolaApp.Ui<JSONObject>() {
            @Override
            public void onUi(JSONObject result) {
                if (result == null) {
                    return;
                }
                tiles.clear();
                JSONArray list = result.optJSONArray("tiles");
                if (list != null) {
                    for (int i = 0; i < list.length(); i++) {
                        JSONObject tile = list.optJSONObject(i);
                        if (tile != null) {
                            tiles.add(tile);
                        }
                    }
                }
                paintInstall();
            }
        });
    }

    /**
     * The desktop's defaults: the item's primary loader when the provider
     * has files for it, else the first; then the newest game version that
     * loader covers.
     */
    private void applyDefaults() {
        String primary = primaryLoader();
        pickedLoader = 0;
        for (int i = 0; i < loaders.size(); i++) {
            if (loaders.get(i).equalsIgnoreCase(primary)) {
                pickedLoader = i;
                break;
            }
        }
        pickedVersion = 0;
        for (int i = 0; i < gameVersions.size(); i++) {
            if (!matching(gameVersions.get(i), pickedLoaderLabel()).isEmpty()) {
                pickedVersion = i;
                break;
            }
        }
        pickedFile = 0;
    }

    /** The first loader tag of the item ("fabric" → "Fabric"). */
    private String primaryLoader() {
        JSONArray categories = item.optJSONArray("categories");
        if (categories != null) {
            for (int i = 0; i < categories.length(); i++) {
                String cat = categories.optString(i, "").toLowerCase();
                if ("fabric".equals(cat) || "quilt".equals(cat)
                        || "neoforge".equals(cat) || "forge".equals(cat)) {
                    return Character.toUpperCase(cat.charAt(0)) + cat.substring(1);
                }
            }
        }
        return "Fabric";
    }

    /** The files matching a game version + loader pair (the desktop's
     * ModFiles::matching, including the "loaders are renderer names"
     * shader case: an empty loader list matches every loader). */
    private List<JSONObject> matching(String gameVersion, String loader) {
        List<JSONObject> out = new ArrayList<JSONObject>();
        for (JSONObject file : files) {
            if (!hasString(file.optJSONArray("game_versions"), gameVersion)) {
                continue;
            }
            if (loaders.isEmpty() || loader.isEmpty() || "Any".equals(loader)) {
                out.add(file);
                continue;
            }
            if (hasString(file.optJSONArray("loaders"), loader)) {
                out.add(file);
            }
        }
        return out;
    }

    private static boolean hasString(JSONArray list, String value) {
        if (list == null || value == null) {
            return false;
        }
        for (int i = 0; i < list.length(); i++) {
            if (value.equals(list.optString(i, ""))) {
                return true;
            }
        }
        return false;
    }

    private String pickedVersionLabel() {
        return gameVersions.isEmpty() ? "" : gameVersions.get(pickedVersion);
    }

    private String pickedLoaderLabel() {
        return loaders.isEmpty() ? "" : loaders.get(pickedLoader);
    }

    /** The desktop's picked_target: the loader reads "Any" when the
     * provider carries no loader tags. */
    private String pickedTargetLoader() {
        return loaders.isEmpty() ? "Any" : loaders.get(pickedLoader);
    }

    private List<JSONObject> pickedMatching() {
        if (gameVersions.isEmpty()) {
            return new ArrayList<JSONObject>();
        }
        return matching(pickedVersionLabel(), pickedLoaderLabel());
    }

    // ----------------------------------------------------------------
    // Rendering

    private void paintError(String error) {
        lastError = error;
        final FolaTheme.Spec theme = FolaApp.get().theme();
        installSlot.removeAllViews();
        LinearLayout banner = Ui.row(activity, 0);
        banner.setBackground(Ui.rounded(activity, theme.errorContainer, 18));
        int pad = Ui.dp(activity, profile.tablet ? 16 : 12);
        banner.setPadding(pad, pad, pad, pad);
        TextView text = Ui.text(activity, error, 13, theme.onErrorContainer, false);
        text.setLineSpacing(Ui.dp(activity, 2), 1f);
        banner.addView(text, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        installSlot.addView(banner, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    private void paintPickers() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        pickersRow.removeAllViews();
        fileDetailSlot.removeAllViews();
        if (gameVersions.isEmpty() && loaders.isEmpty()) {
            return;
        }

        // The three menus: Minecraft / Loader / Version (each max 30
        // options, like the desktop).
        pickersRow.addView(menu("Minecraft", limit(gameVersions.toArray(new String[0]), 30),
                pickedVersion, new ControlPick() {
                    @Override
                    public void onPick(int index) {
                        pickedVersion = index;
                        pickedFile = 0;
                        paintPickers();
                        paintInstall();
                    }
                }), new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT));
        if (!loaders.isEmpty()) {
            LinearLayout.LayoutParams loaderLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT);
            loaderLp.leftMargin = Ui.dp(activity, 8);
            pickersRow.addView(menu("Loader", loaders.toArray(new String[0]),
                    pickedLoader, new ControlPick() {
                        @Override
                        public void onPick(int index) {
                            pickedLoader = index;
                            pickedFile = 0;
                            paintPickers();
                            paintInstall();
                        }
                    }), loaderLp);
        }
        List<JSONObject> matched = pickedMatching();
        String[] fileOptions = new String[Math.min(matched.size(), 30)];
        for (int i = 0; i < fileOptions.length; i++) {
            fileOptions[i] = matched.get(i).optString("label", "");
        }
        if (!loaders.isEmpty() || !gameVersions.isEmpty()) {
            LinearLayout.LayoutParams fileLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT);
            fileLp.leftMargin = Ui.dp(activity, 8);
            pickersRow.addView(menu("Version",
                    fileOptions.length > 0 ? fileOptions : new String[]{"No file for this pick"},
                    pickedFile, new ControlPick() {
                        @Override
                        public void onPick(int index) {
                            pickedFile = index;
                            paintPickers();
                        }
                    }), fileLp);
        }

        // The file detail line: published · size.
        if (pickedFile < matched.size()) {
            JSONObject file = matched.get(pickedFile);
            String published = Ui.relativeTime(file.optString("date_published", ""));
            long size = file.optLong("size");
            String detail = (published.isEmpty() ? "" : published)
                    + (published.isEmpty() || size <= 0 ? "" : " \u00B7 ")
                    + (size > 0 ? Ui.humanBytes(size) : "");
            if (!detail.isEmpty()) {
                TextView line = Ui.text(activity, detail, 12, theme.onSurfaceVariant, false);
                LinearLayout.LayoutParams lineLp = Ui.linear(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                lineLp.topMargin = Ui.dp(activity, 6);
                fileDetailSlot.addView(line, lineLp);
            }
        }
    }

    /** The install section: the matching instances only. */
    private void paintInstall() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        if (gameVersions.isEmpty() && loaders.isEmpty()) {
            return; // still loading or the error banner owns the slot
        }
        installSlot.removeAllViews();

        String gameVersion = pickedVersionLabel();
        String loader = pickedTargetLoader();
        boolean requireLoader = isMod();

        LinearLayout section = Ui.row(activity, 0);
        section.addView(Ui.icon(activity, R.drawable.ic_extension,
                theme.onSurfaceVariant, 16), new LinearLayout.LayoutParams(
                        Ui.dp(activity, 16), Ui.dp(activity, 16)));
        LinearLayout.LayoutParams titleLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        titleLp.leftMargin = Ui.dp(activity, 6);
        section.addView(Ui.text(activity,
                "Install into a " + loader + " " + gameVersion + " instance",
                13, theme.onSurfaceVariant, true), titleLp);
        LinearLayout.LayoutParams sectionLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        sectionLp.topMargin = Ui.dp(activity, 14);
        sectionLp.bottomMargin = Ui.dp(activity, 8);
        installSlot.addView(section, sectionLp);

        int matched = 0;
        for (JSONObject tile : tiles) {
            JSONObject cfg = tile.optJSONObject("cfg");
            if (cfg == null) {
                continue;
            }
            // The desktop's instance_supports_content: same game version
            // always; the loader too, but only for mods (shader / resource
            // packs run on any loader).
            if (!gameVersion.equals(cfg.optString("game_version", ""))) {
                continue;
            }
            if (requireLoader && !loader.equals(cfg.optString("loader", ""))) {
                continue;
            }
            matched++;
            installSlot.addView(instanceRow(tile, cfg), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        if (matched == 0) {
            LinearLayout empty = Ui.column(activity, 0);
            empty.setBackground(Ui.rounded(activity, theme.surface, 16));
            int pad = Ui.dp(activity, profile.tablet ? 20 : 16);
            empty.setPadding(pad, pad, pad, pad);
            empty.addView(Ui.text(activity, "No matching instance",
                    14, theme.onBackground, true));
            empty.addView(Ui.text(activity,
                    "Create a " + (requireLoader ? loader + " " : "")
                            + gameVersion + " instance first \u2014 "
                            + "the pick only installs into instances that can run it.",
                    12, theme.onSurfaceVariant, false));
            installSlot.addView(empty, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
    }

    /** One installable instance row. */
    private LinearLayout instanceRow(final JSONObject tile, final JSONObject cfg) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        final String rel = tile.optString("rel", "");
        final String name = cfg.optString("name", "");

        LinearLayout row = Ui.row(activity, 0);
        row.setBackground(Ui.ripple(activity, theme.surface, Ui.R_ROW));
        int pad = Ui.dp(activity, profile.tablet ? 14 : 10);
        row.setPadding(pad, pad, pad, pad);

        LinearLayout iconBox = Ui.column(activity, 0);
        iconBox.setGravity(Gravity.CENTER);
        iconBox.setBackground(Ui.rounded(activity, theme.secondaryContainer, 12));
        iconBox.addView(Ui.icon(activity, R.drawable.ic_deployed_code,
                theme.onSecondaryContainer, 18), new LinearLayout.LayoutParams(
                        Ui.dp(activity, 18), Ui.dp(activity, 18)));
        row.addView(iconBox, new LinearLayout.LayoutParams(
                Ui.dp(activity, 34), Ui.dp(activity, 34)));

        LinearLayout texts = Ui.column(activity, 0);
        TextView title = Ui.text(activity, name, 14, theme.onBackground, true);
        title.setMaxLines(1);
        title.setEllipsize(TextUtils.TruncateAt.END);
        texts.addView(title, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        String group = Ui.textOrEmpty(tile, "group", "");
        String meta = cfg.optString("loader", "") + " \u00B7 "
                + cfg.optString("game_version", "")
                + (group.isEmpty() || "null".equals(group) ? "" : " \u00B7 in " + group);
        texts.addView(Ui.text(activity, meta, 12, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        row.addView(texts, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        TextView install = ModeSelectView.pillButton(activity, "Install",
                theme.primary, theme.onPrimary, 18);
        Ui.size(install, 13);
        // Hugs its label (never wider than the row allows), 88dp at least.
        install.setMinimumWidth(Ui.dp(activity, 88));
        LinearLayout.LayoutParams installLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44));
        installLp.leftMargin = Ui.dp(activity, 8);
        row.addView(install, installLp);
        install.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                install(rel, name);
            }
        });
        return row;
    }

    /** True for content that requires the same loader (mods). */
    private boolean isMod() {
        return "Mod".equalsIgnoreCase(item.optString("kind", ""));
    }

    /** The desktop's install_mod_into_instance. */
    private void install(final String rel, final String instanceName) {
        List<JSONObject> matched = pickedMatching();
        if (pickedFile >= matched.size()) {
            return;
        }
        final JSONObject file = matched.get(pickedFile);
        final String gameVersion = pickedVersionLabel();
        final String loader = pickedTargetLoader();
        final String label = file.optString("label", "");

        JSONObject origin = new JSONObject();
        try {
            origin.put("source", item.optString("source", "").toLowerCase());
            origin.put("project_id", item.optString("id", ""));
            origin.put("label", label);
            origin.put("game_version", gameVersion);
            origin.put("loader", loader);
        } catch (Exception ignored) {
        }

        setBusy("Downloading " + label + "\u2026");
        final int myGeneration = ++generation;
        final String kind = isMod() ? "mod" : item.optString("kind", "mod").toLowerCase();
        final String fileJson = file.toString();
        final String originJson = origin.toString();
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.modInstall(rel, kind, fileJson, originJson);
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                setBusy("");
                try {
                    JSONObject parsed = raw == null
                            ? new JSONObject() : new JSONObject(raw);
                    if (parsed.optBoolean("ok")) {
                        shell.showNotice("Installed " + label
                                + " into " + instanceName + ".");
                        shell.closeModPage();
                    } else {
                        paintError(parsed.optString("error",
                                "Could not install " + label + "."));
                    }
                } catch (Exception e) {
                    paintError("Could not install " + label + ".");
                }
            }
        });
    }

    // ----------------------------------------------------------------
    // The picker menu (the Discover tab's pattern)

    private interface ControlPick {
        void onPick(int index);
    }

    /** A menu button: opens a small popup with the options. */
    private TextView menu(String label, final String[] options,
                          final int selectedOption, final ControlPick onPick) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        final TextView menu = Ui.text(activity,
                label + ": " + (selectedOption < options.length && selectedOption >= 0
                        ? options[selectedOption] : "\u2014"),
                13, theme.primary, true);
        // "Version: <file label>" stays on one line inside a capped pill.
        Ui.ellipsis(menu);
        menu.setMaxWidth(Ui.dp(activity, 160));
        menu.setBackground(Ui.ripple(activity, theme.surfaceHighest, Ui.R_CHIP));
        menu.setPadding(Ui.dp(activity, 12), Ui.dp(activity, 7),
                Ui.dp(activity, 12), Ui.dp(activity, 7));
        menu.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showMenuPopup(menu, options, selectedOption, onPick);
            }
        });
        return menu;
    }

    /**
     * Up to 30 options in a card no taller than the window, closed the
     * moment one is picked.
     */
    private void showMenuPopup(View anchor, final String[] options, int selectedOption,
                               final ControlPick onPick) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        final android.widget.PopupWindow[] holder = new android.widget.PopupWindow[1];
        android.widget.ScrollView list = org.fola.folamc.ui.dialogs.Dialogs.card(activity,
                menuList(options, selectedOption, new ControlPick() {
                    @Override
                    public void onPick(int index) {
                        holder[0].dismiss();
                        onPick.onPick(index);
                    }
                }));
        holder[0] = new android.widget.PopupWindow(list,
                Ui.dp(activity, profile.menuWidthDp(240)),
                ViewGroup.LayoutParams.WRAP_CONTENT, true);
        holder[0].setBackgroundDrawable(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        holder[0].setOutsideTouchable(true);
        holder[0].showAsDropDown(anchor, 0, Ui.dp(activity, 4));
    }

    private LinearLayout menuList(final String[] options, int selectedOption,
                                   final ControlPick onPick) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout column = Ui.column(activity, 0);
        column.setBackground(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        int pad = Ui.dp(activity, 6);
        column.setPadding(pad, pad, pad, pad);
        for (int i = 0; i < options.length; i++) {
            final int index = i;
            LinearLayout row = Ui.row(activity, 0);
            row.setPadding(Ui.dp(activity, 12), Ui.dp(activity, 10),
                    Ui.dp(activity, 12), Ui.dp(activity, 10));
            row.setBackground(Ui.ripple(activity, theme.surfaceHigh, Ui.R_ROW));
            row.addView(Ui.text(activity, options[i], 14,
                    index == selectedOption ? theme.primary : theme.onBackground,
                    index == selectedOption));
            row.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    onPick.onPick(index);
                }
            });
            column.addView(row, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
        return column;
    }

    private static String[] limit(String[] values, int max) {
        if (values.length <= max) {
            return values;
        }
        String[] out = new String[max];
        System.arraycopy(values, 0, out, 0, max);
        return out;
    }

    // ----------------------------------------------------------------
    // The icon (the Discover tab's loader)

    private void loadIcon(final ImageView icon, final String url) {
        if (url == null || url.isEmpty()) {
            return;
        }
        FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                String path = "";
                try {
                    String raw = Launcher.catalogIconPath(url);
                    path = new JSONObject(raw).optString("path", "");
                } catch (Exception ignored) {
                }
                final String finalPath = path;
                FolaApp.get().ui(new Runnable() {
                    @Override
                    public void run() {
                        if (finalPath.isEmpty()) {
                            return;
                        }
                        try {
                            Bitmap bitmap = BitmapFactory.decodeFile(finalPath);
                            if (bitmap != null) {
                                icon.setColorFilter(null);
                                icon.setImageBitmap(bitmap);
                            }
                        } catch (Exception ignored) {
                        }
                    }
                });
            }
        });
    }
}
