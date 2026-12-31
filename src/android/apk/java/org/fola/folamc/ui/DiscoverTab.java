package org.fola.folamc.ui;

import android.graphics.Color;

import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.os.Handler;
import android.os.Looper;
import android.text.Editable;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.BaseAdapter;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ListView;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.json.JSONArray;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;

/**
 * The Discover tab — Modrinth + CurseForge browsing (and FTB's modpacks,
 * offered on the Modpacks category) with the desktop's sort/view controls,
 * 180ms-debounced search, source and category chips, recycled card rows,
 * and Install opening the real flows through the shared bridge. Modpacks,
 * Mods, Resource Packs and Shaders are live lists (exactly the desktop's
 * serving set); Data Packs and Servers are placeholders (the desktop's too).
 */
public final class DiscoverTab extends LinearLayout {

    private static final String[] CATEGORIES = {
            "Modpacks", "Mods", "Resource Packs", "Data Packs", "Shaders", "Servers",
    };
    private static final String[] CATEGORY_KINDS = {
            "modpack", "mod", "resourcepack", "", "shader", "",
    };
    private static final String[] SORT_LABELS = {
            "Relevance", "Downloads", "Follows", "Recently created", "Recently updated",
    };
    private static final String[] VIEW_LABELS = {"30", "60", "100", "Unlimited"};
    /**
     * The source chips in the chip row's order: the key the bridge's
     * {@code catalogItems} / {@code searchLive} take, and the label the chip
     * (and the Discord presence) shows. FTB publishes modpacks only, so its
     * chip is offered on the Modpacks category alone.
     */
    private static final String[] SOURCE_KEYS = {"modrinth", "curseforge", "ftb"};
    private static final String[] SOURCE_LABELS = {"Modrinth", "CurseForge", "FTB"};
    private static final int SOURCE_MODRINTH = 0;
    private static final int SOURCE_FTB = 2;

    /**
     * The alpha-blend the discover-card washes use: accent over the
     * theme surface. Lives on the top-level class on purpose: javac's
     * Android source level rejects static members declared inside an
     * inner class (the CardAdapter), and the whole tab shares this.
     */
    private static int blend(int base, int accent, int alpha) {
        int r = (accent >> 16) & 0xFF;
        int g = (accent >> 8) & 0xFF;
        int b = accent & 0xFF;
        int baseR = (base >> 16) & 0xFF;
        int baseG = (base >> 8) & 0xFF;
        int baseB = base & 0xFF;
        r = (r * alpha + baseR * (255 - alpha)) / 255;
        g = (g * alpha + baseG * (255 - alpha)) / 255;
        b = (b * alpha + baseB * (255 - alpha)) / 255;
        return (0xFF << 24) | (r << 16) | (g << 8) | b;
    }

    private final Activity activity;
    private final MainView shell;
    private final Handler main = new Handler(Looper.getMainLooper());
    private DeviceProfile profile;

    private int category = 0;
    private int sort = 1;          // default: Downloads (desktop default)
    private int viewLimit = 30;
    private int source = SOURCE_MODRINTH;   // the selected source chip (default Modrinth)
    private String query = "";
    private String searchText = "";
    private boolean restoringSearch;

    private TextView heading;
    private TextView countView;
    private View busyDot;
    private LinearLayout noticeSlot;
    private EditText search;
    private LinearLayout categoryRow;
    private ListView list;
    private final List<JSONObject> items = new ArrayList<JSONObject>();
    private final CardAdapter adapter = new CardAdapter();
    private int searchGeneration;

    public DiscoverTab(Activity activity, MainView shell) {
        this(activity, shell, DeviceProfile.of(activity.getResources()));
    }

    public DiscoverTab(Activity activity, MainView shell, DeviceProfile profile) {
        super(activity);
        this.activity = activity;
        this.shell = shell;
        this.profile = profile != null ? profile : DeviceProfile.of(activity.getResources());
        setOrientation(VERTICAL);
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        build();
    }

    /**
     * Re-flow paddings and card geometry on rotation/fold/resize. Category,
     * source, sort, view limit, search text and loaded items stay intact, and
     * the search row remains child index 2 for {@link #paintSourceChips()}.
     */
    public void applyProfile(DeviceProfile newProfile) {
        if (newProfile == null) {
            return;
        }
        this.profile = newProfile;
        String keepText = searchText;
        // Invalidate any debounced search queued under the old views; the
        // explicit reload below already uses the restored text.
        searchGeneration++;
        removeAllViews();
        build();
        if (!keepText.isEmpty()) {
            restoringSearch = true;
            search.setText(keepText);
            restoringSearch = false;
        }
        if (categoryIsLive() && !items.isEmpty()) {
            countView.setText(items.size() + " projects");
        }
        reload();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        setBackgroundColor(theme.background);

        // ── header ───────────────────────────────────────────────────────
        LinearLayout header = Ui.row(activity, 0);
        int hpad = Ui.dp(activity, profile.pageSidePaddingDp(24));
        header.setPadding(hpad, Ui.dp(activity, 18), hpad, 0);

        heading = Ui.text(activity, "Discover modpacks", 22, theme.onBackground, true);
        header.addView(heading, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        busyDot = new View(activity);
        busyDot.setVisibility(View.INVISIBLE);
        busyDot.setBackground(Ui.dot(activity, theme.primary, Ui.dp(activity, 10)));
        LinearLayout.LayoutParams busyLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 10), Ui.dp(activity, 10));
        busyLp.gravity = Gravity.CENTER_VERTICAL;
        busyLp.rightMargin = Ui.dp(activity, 8);
        header.addView(busyDot, busyLp);

        countView = Ui.text(activity, "0 projects", 14, theme.onSurfaceVariant, false);
        header.addView(countView, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        addView(header, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        TextView sub = Ui.text(activity,
                "Browse mods and modpacks from Modrinth, CurseForge & FTB",
                13, theme.onSurfaceVariant, false);
        sub.setPadding(hpad, 0, hpad, 0);
        addView(sub, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // ── search + source chips ─────────────────────────────────────
        LinearLayout searchRow = Ui.row(activity, 0);
        searchRow.setPadding(hpad, Ui.dp(activity, 10), hpad, 0);

        search = new EditText(activity);
        search.setHint("Search modpacks, mods, and more...");
        search.setTextSize(14);
        search.setTextColor(theme.onBackground);
        search.setHintTextColor(theme.onSurfaceFaint);
        search.setBackground(Ui.outlinedField(activity, theme.surface,
                theme.outlineVariant, 14));
        int spad = Ui.dp(activity, 12);
        search.setPadding(spad, 0, spad, 0);
        search.setSingleLine(true);
        search.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int a, int b, int c) {
            }

            @Override
            public void onTextChanged(CharSequence s, int a, int b, int c) {
            }

            @Override
            public void afterTextChanged(Editable s) {
                searchText = s.toString();
                query = searchText.trim().toLowerCase();
                if (restoringSearch) {
                    return;
                }
                final int gen = ++searchGeneration;
                main.postDelayed(new Runnable() {
                    @Override
                    public void run() {
                        if (gen == searchGeneration) {
                            reload();
                        }
                    }
                }, 180);
            }
        });
        searchRow.addView(search, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        // One chip per source; a chip is known by its key (its tag). The
        // row is built once — paintSourceChips() offers the FTB chip on the
        // Modpacks category alone.
        for (int i = 0; i < SOURCE_LABELS.length; i++) {
            final int index = i;
            searchRow.addView(chip(SOURCE_LABELS[i], SOURCE_KEYS[i], new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    source = index;
                    paintSourceChips();
                    reload();
                }
            }));
        }
        addView(searchRow, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // ── category chips ────────────────────────────────────────────
        android.widget.HorizontalScrollView chips = new android.widget.HorizontalScrollView(activity);
        chips.setHorizontalScrollBarEnabled(false);
        categoryRow = new LinearLayout(activity);
        categoryRow.setOrientation(HORIZONTAL);
        int cpad = Ui.dp(activity, 8);
        categoryRow.setPadding(cpad, cpad, cpad, cpad);
        for (int i = 0; i < CATEGORIES.length; i++) {
            final int index = i;
            TextView chip = Ui.pill(activity, CATEGORIES[i],
                    theme.onSurfaceVariant, theme.surfaceHighest);
            chip.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 7), Ui.dp(activity, 14), Ui.dp(activity, 7));
            chip.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    selectCategory(index);
                }
            });
            categoryRow.addView(chip, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            if (i < CATEGORIES.length - 1) {
                android.view.View gap = new android.view.View(activity);
                categoryRow.addView(gap, new LinearLayout.LayoutParams(Ui.dp(activity, 8), 0));
            }
        }
        chips.addView(categoryRow, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        addView(chips, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // ── sort + view controls ──────────────────────────────────────
        LinearLayout controls = Ui.row(activity, 0);
        controls.setPadding(hpad, 0, hpad, Ui.dp(activity, 4));
        controls.addView(controlMenu("Sort by: " + SORT_LABELS[sort],
                SORT_LABELS, sort, new ControlPick() {
            @Override
            public void onPick(int index) {
                sort = index;
                reload();
            }
        }));
        android.view.View gap = new android.view.View(activity);
        controls.addView(gap, new LinearLayout.LayoutParams(Ui.dp(activity, 12), 0));
        controls.addView(controlMenu("View: " + VIEW_LABELS[viewLimitIndex()],
                VIEW_LABELS, viewLimitIndex(), new ControlPick() {
            @Override
            public void onPick(int index) {
                viewLimit = index == 0 ? 0 : Integer.parseInt(VIEW_LABELS[index]);
                reload();
            }
        }));
        addView(controls, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // ── notice banner slot ─────────────────────────────────────────
        noticeSlot = Ui.column(activity, 0);
        noticeSlot.setPadding(hpad, Ui.dp(activity, 6), hpad, 0);
        addView(noticeSlot, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // ── the list ──────────────────────────────────────────────────
        list = new ListView(activity);
        list.setDivider(null);
        list.setDividerHeight(0);
        list.setAdapter(adapter);
        list.setPadding(hpad, Ui.dp(activity, 8), hpad, Ui.dp(activity, 16));
        list.setClipToPadding(false);
        addView(list, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        paintCategoryChips();
        paintSourceChips();
    }

    private interface ControlPick {
        void onPick(int index);
    }

    /** A menu button: opens a small popup with the options. */
    private TextView controlMenu(String label, final String[] options,
                                 final int selectedOption, final ControlPick onPick) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        final TextView menu = Ui.text(activity, label, 13, theme.primary, true);
        menu.setBackground(Ui.ripple(activity, theme.surfaceHighest, Ui.R_CHIP));
        menu.setPadding(Ui.dp(activity, 12), Ui.dp(activity, 7), Ui.dp(activity, 12), Ui.dp(activity, 7));
        menu.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                android.widget.PopupWindow popup = new android.widget.PopupWindow(
                        menuList(options, selectedOption, onPick),
                        Ui.dp(activity, profile.menuWidthDp(210)),
                        ViewGroup.LayoutParams.WRAP_CONTENT, true);
                popup.setBackgroundDrawable(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
                popup.setOutsideTouchable(true);
                popup.showAsDropDown(menu, 0, Ui.dp(activity, 4));
            }
        });
        return menu;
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
            row.setPadding(Ui.dp(activity, 12), Ui.dp(activity, 10), Ui.dp(activity, 12), Ui.dp(activity, 10));
            row.setBackground(Ui.ripple(activity, theme.surfaceHigh, Ui.R_ROW));
            row.addView(Ui.text(activity, options[i], 14,
                    index == selectedOption ? theme.primary : theme.onBackground,
                    index == selectedOption));
            row.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    onPick.onPick(index);
                    // Dismiss: the row's popup window is not reachable here
                    // directly; tapping an option also refreshes the view.
                }
            });
            column.addView(row, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
        return column;
    }

    private int viewLimitIndex() {
        for (int i = 0; i < VIEW_LABELS.length; i++) {
            if (VIEW_LABELS[i].equals(String.valueOf(viewLimit))) {
                return i;
            }
        }
        return 3;
    }

    /** One source chip, tagged with the bridge's source key. */
    private TextView chip(String label, String key, View.OnClickListener click) {
        TextView chip = Ui.pill(activity, label,
                FolaApp.get().theme().onSurfaceVariant, FolaApp.get().theme().surfaceHighest);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.leftMargin = Ui.dp(activity, 8);
        chip.setOnClickListener(click);
        chip.setTag(key);
        return chip;
    }

    /**
     * Repaints the source chips for the selected source (the chip row's own
     * select treatment — the active tint), and offers the FTB chip on the
     * Modpacks category alone: FTB publishes modpacks and nothing else.
     */
    private void paintSourceChips() {
        FolaTheme.Spec theme = FolaApp.get().theme();
        String selected = SOURCE_KEYS[source];
        boolean ftbOffered = ftbOffered();
        LinearLayout searchRow = (LinearLayout) getChildAt(2);
        for (int i = 0; i < searchRow.getChildCount(); i++) {
            View child = searchRow.getChildAt(i);
            if (!(child instanceof TextView)) {
                continue;
            }
            // A chip carries its source key as the tag; the search field
            // has none and keeps the look it has under Modrinth.
            String key = child.getTag() instanceof String
                    ? (String) child.getTag() : SOURCE_KEYS[SOURCE_MODRINTH];
            if (SOURCE_KEYS[SOURCE_FTB].equals(key)) {
                child.setVisibility(ftbOffered ? View.VISIBLE : View.GONE);
            }
            boolean active = key.equals(selected);
            ((TextView) child).setTextColor(active ? theme.onPrimaryContainer : theme.onSurfaceVariant);
            child.setBackground(Ui.rounded(activity,
                    active ? theme.primaryContainer : theme.surfaceHighest, Ui.R_CHIP));
        }
    }

    /** True on the one category FTB serves (it publishes modpacks only). */
    private boolean ftbOffered() {
        return "modpack".equals(CATEGORY_KINDS[category]);
    }

    private void paintCategoryChips() {
        FolaTheme.Spec theme = FolaApp.get().theme();
        for (int i = 0; i < categoryRow.getChildCount(); i++) {
            View child = categoryRow.getChildAt(i);
            if (!(child instanceof TextView)) {
                continue;
            }
            boolean active = i / 2 == category;
            TextView chip = (TextView) child;
            chip.setTextColor(active ? theme.onPrimaryContainer : theme.onSurfaceVariant);
            chip.setBackground(Ui.rounded(activity,
                    active ? theme.primaryContainer : theme.surfaceHighest, Ui.R_CHIP));
        }
    }

    /** True when this category has data (Modpacks, Mods, Resource Packs
     * and Shaders — the desktop's live set). */
    private boolean categoryIsLive() {
        return !CATEGORY_KINDS[category].isEmpty();
    }

    /**
     * Jump to one category tab (the details view's Add-more Browse, §8):
     * the desktop's discover_tab_for mapping — mods → Mods (1),
     * resourcepacks → Resource Packs (2), shaders → Shaders (4).
     */
    public void openCategory(int index) {
        selectCategory(index);
    }

    private void selectCategory(int index) {
        category = index;
        // The chip row follows the category: FTB's chip is offered on
        // Modpacks alone, so leaving that category while FTB is selected
        // hands the list back to Modrinth.
        if (source == SOURCE_FTB && !ftbOffered()) {
            source = SOURCE_MODRINTH;
        }
        paintCategoryChips();
        paintSourceChips();
        reload();
    }

    public void reload() {
        final String kind = CATEGORY_KINDS[category];
        final String sourceKey = SOURCE_KEYS[source];
        final boolean ftb = source == SOURCE_FTB;
        // Discord Rich Presence parity: the desktop's presence_activity
        // maps the Discover tab to Activity::discover(tab, source).
        FolaApp.discordScreen("discover",
                CATEGORIES[category] + "|" + SOURCE_LABELS[source]);
        heading.setText("Discover " + CATEGORIES[category].toLowerCase());
        if (!categoryIsLive()) {
            items.clear();
            adapter.notifyDataSetChanged();
            countView.setText("0 projects");
            paintPlaceholder();
            return;
        }
        paintNotice(null, 0);
        busyDot.setVisibility(View.VISIBLE);

        FolaApp.get().call(new FolaApp.LauncherCall<JSONArray>() {
            @Override
            public JSONArray run() throws Exception {
                String raw;
                if (query == null || query.isEmpty()) {
                    raw = Launcher.catalogItems(sourceKey, kind);
                } else if (ftb) {
                    // FTB has no search endpoint — its index is searched in
                    // place. The shared cache search would answer with every
                    // source's projects under this chip, so a query goes
                    // straight to the local search (it builds the index when
                    // the cache has none), and that answer is the list.
                    JSONObject answer = new JSONObject(
                            Launcher.searchLive(sourceKey, kind, query));
                    // A failed index fetch is said, not shown as "no matches".
                    if (answer.has("error")) {
                        paintNotice(answer.optString("error",
                                "FTB's pack index could not be read."), 2);
                        return new JSONArray();
                    }
                    JSONArray packs = answer.optJSONArray("items");
                    return packs != null ? packs : new JSONArray();
                } else {
                    raw = Launcher.catalogSearch(query);
                }
                JSONObject parsed = new JSONObject(raw);
                JSONArray cached = parsed.optJSONArray("items");
                // The desktop's fallback: when the cache holds nothing the
                // live provider search answers instead, so a fresh install
                // still shows real cards.
                if ((cached == null || cached.length() == 0) && !query.isEmpty()) {
                    raw = Launcher.searchLive(sourceKey, kind, query);
                    JSONObject live = new JSONObject(raw);
                    JSONArray liveItems = live.optJSONArray("items");
                    if (liveItems != null && liveItems.length() > 0) {
                        return liveItems;
                    }
                }
                return cached;
            }
        }, new FolaApp.Ui<JSONArray>() {
            @Override
            public void onUi(JSONArray result) {
                busyDot.setVisibility(View.INVISIBLE);
                items.clear();
                if (result != null) {
                    for (int i = 0; i < result.length(); i++) {
                        JSONObject item = result.optJSONObject(i);
                        if (item != null) {
                            items.add(item);
                        }
                    }
                }
                sortItems();
                countView.setText(items.size() + " projects");
                adapter.notifyDataSetChanged();
                adapter.lastAnimatedRow = -1;
                if (items.isEmpty()) {
                    paintEmpty();
                }
            }
        });
    }

    private void sortItems() {
        java.util.Collections.sort(items, new java.util.Comparator<JSONObject>() {
            @Override
            public int compare(JSONObject a, JSONObject b) {
                try {
                    switch (sort) {
                        case 0:
                            return 0;
                        case 2:
                            return Long.compare(b.optLong("follows"), a.optLong("follows"));
                        case 3:
                            return string(b.optString("created_at"))
                                    .compareTo(string(a.optString("created_at")));
                        case 4:
                            return string(b.optString("updated_at"))
                                    .compareTo(string(a.optString("updated_at")));
                        default:
                            return Long.compare(b.optLong("downloads"), a.optLong("downloads"));
                    }
                } catch (Exception e) {
                    return 0;
                }
            }

            private String string(String value) {
                return value == null ? "" : value;
            }
        });
        int limit = viewLimit == 0 ? items.size() : viewLimit;
        if (items.size() > limit) {
            items.subList(limit, items.size()).clear();
        }
    }

    private void paintPlaceholder() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        noticeSlot.removeAllViews();
        LinearLayout card = Ui.column(activity, 0);
        card.setBackground(Ui.rounded(activity, theme.surface, 16));
        int pad = Ui.dp(activity, 18);
        card.setPadding(pad, pad, pad, pad);
        card.addView(Ui.text(activity, CATEGORIES[category] + " are coming soon",
                15, theme.onBackground, true));
        card.addView(Ui.text(activity,
                "Modpacks, Mods, Resource Packs and Shaders are live from "
                        + "Modrinth, CurseForge and FTB right now.",
                13, theme.onSurfaceVariant, false));
        noticeSlot.addView(card, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    private void paintEmpty() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        noticeSlot.removeAllViews();
        LinearLayout card = Ui.column(activity, 0);
        card.setBackground(Ui.rounded(activity, theme.surface, 16));
        int pad = Ui.dp(activity, 18);
        card.setPadding(pad, pad, pad, pad);
        boolean searching = query != null && !query.isEmpty();
        boolean ftb = source == SOURCE_FTB;
        card.addView(Ui.text(activity, searching
                ? "No matches for \u201C" + query + "\u201D"
                : "No " + CATEGORIES[category].toLowerCase() + " cached yet.",
                15, theme.onBackground, true));
        // FTB's list is a local index, not a fetched catalog: with no pack
        // cached yet, the card says how the index arrives. A search that
        // finds nothing stays "Try a different search." — the local search
        // builds a missing index itself, so a miss there is a real miss.
        card.addView(Ui.text(activity, searching
                ? "Try a different search."
                : ftb
                        ? "FTB's packs are indexed on first use \u2014 "
                                + "fetch again or try again."
                        : "Pull data from the catalog or try the other source.",
                13, theme.onSurfaceVariant, false));

        TextView fetch = ModeSelectView.pillButton(activity, "Fetch again",
                theme.secondaryContainer, theme.onSecondaryContainer, 20);
        LinearLayout.LayoutParams fetchLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44));
        fetchLp.topMargin = Ui.dp(activity, 10);
        card.addView(fetch, fetchLp);
        fetch.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                fetchAll();
            }
        });
        noticeSlot.addView(card, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    private void fetchAll() {
        busyDot.setVisibility(View.VISIBLE);
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.catalogFetchAll();
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                busyDot.setVisibility(View.INVISIBLE);
                try {
                    JSONObject parsed = raw == null ? new JSONObject() : new JSONObject(raw);
                    boolean ok = parsed.optBoolean("ok");
                    paintNotice(ok ? "The catalogs are up to date."
                            : "Some catalogs did not update — try again.", ok ? 1 : 2);
                } catch (Exception e) {
                    paintNotice("The fetch failed.", 2);
                }
                reload();
            }
        });
    }

    /** One notice banner: kind 1 = success (auto-dismiss 6s), 2 = error. */
    private void paintNotice(String message, int kind) {
        noticeSlot.removeAllViews();
        if (message == null) {
            return;
        }
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout banner = Ui.row(activity, 0);
        int bg = kind == 1 ? theme.secondaryContainer : theme.errorContainer;
        int fg = kind == 1 ? theme.onSecondaryContainer : theme.onErrorContainer;
        banner.setBackground(Ui.rounded(activity, bg, 16));
        int pad = Ui.dp(activity, 14);
        banner.setPadding(pad, pad, pad, pad);
        TextView text = Ui.text(activity, message, 13, fg, true);
        text.setLineSpacing(Ui.dp(activity, 2), 1f);
        banner.addView(text, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        noticeSlot.addView(banner, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        if (kind == 1) {
            main.postDelayed(new Runnable() {
                @Override
                public void run() {
                    noticeSlot.removeAllViews();
                }
            }, 6000);
        }
    }

    // ── the card list ────────────────────────────────────────────────

    private final class CardAdapter extends BaseAdapter {

        private int lastAnimatedRow = -1;

        @Override
        public int getCount() {
            return items.size();
        }

        @Override
        public Object getItem(int position) {
            return items.get(position);
        }

        @Override
        public long getItemId(int position) {
            return position;
        }

        @Override
        public View getView(int position, View convertView, ViewGroup parent) {
            LinearLayout card;
            if (convertView instanceof LinearLayout) {
                card = (LinearLayout) convertView;
                card.removeAllViews();
            } else {
                card = Ui.row(activity, 0);
                card.setBackground(Ui.rounded(activity,
                        FolaApp.get().theme().surface, 22));
                int pad = Ui.dp(activity, profile.tablet ? 20 : 16);
                card.setPadding(pad, pad, pad, pad);
            }
            bind(card, items.get(position));
            // Rows rise in one after another (first layout pass only).
            if (position > lastAnimatedRow) {
                lastAnimatedRow = position;
                Motion.riseIn(card, Math.min(position * 40, 320));
            }
            return card;
        }

        private void bind(final LinearLayout card, final JSONObject item) {
            final FolaTheme.Spec theme = FolaApp.get().theme();

            // Left: the icon.
            final ImageView icon = new ImageView(activity);
            icon.setBackground(Ui.rounded(activity, theme.surfaceHighest, 14));
            icon.setScaleType(ImageView.ScaleType.CENTER_CROP);
            int iconSize = Ui.dp(activity, profile.tablet ? 72 : 64);
            LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(iconSize, iconSize);
            iconLp.rightMargin = Ui.dp(activity, profile.tablet ? 16 : 14);
            card.addView(icon, iconLp);
            icon.setImageResource(R.drawable.ic_inventory_2);
            loadIcon(icon, item.optString("icon_url", ""));
            // The desktop's palette rule (picture 4): the card wears a
            // wash generated from its own logo — the dominant icon color
            // tints the card surface (0x12) and backs the icon square
            // (0x55); tags and text keep their theme roles.
            tintCardFromIcon(card, icon, item.optString("icon_url", ""));

            // Middle: title / author / description / meta.
            LinearLayout middle = Ui.column(activity, 0);
            LinearLayout titleRow = Ui.row(activity, 0);
            titleRow.addView(Ui.text(activity, item.optString("title", ""),
                    16, theme.onBackground, true), new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            middle.addView(titleRow, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

            middle.addView(Ui.text(activity, "by " + item.optString("author", ""),
                    12, theme.onSurfaceVariant, false), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

            TextView desc = Ui.text(activity, item.optString("description", ""),
                    13, theme.onSurfaceVariant, false);
            desc.setMaxLines(2);
            desc.setEllipsize(TextUtils.TruncateAt.END);
            desc.setLineSpacing(Ui.dp(activity, 2), 1f);
            LinearLayout.LayoutParams descLp = Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            descLp.topMargin = Ui.dp(activity, 4);
            middle.addView(desc, descLp);

            // Meta: category chips + stats.
            LinearLayout meta = Ui.row(activity, 0);
            JSONArray categories = item.optJSONArray("categories");
            int chips = 0;
            if (categories != null) {
                for (int i = 0; i < categories.length() && chips < 3; i++) {
                    String cat = categories.optString(i, "");
                    if (cat == null || cat.isEmpty()) {
                        continue;
                    }
                    meta.addView(Ui.pill(activity, cat, theme.onSecondaryContainer,
                            theme.secondaryContainer), new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));
                    chips++;
                }
            }
            meta.addView(Ui.pill(activity, item.optString("kind", "Modpack"),
                    theme.onTertiaryContainer, theme.tertiaryContainer),
                    new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));

            TextView stats = Ui.text(activity,
                    Ui.formatCount(item.optLong("downloads")) + " downloads \u00B7 "
                            + Ui.formatCount(item.optLong("follows")) + " follows",
                    11, theme.onSurfaceFaint, false);
            LinearLayout.LayoutParams statsLp = new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            statsLp.leftMargin = Ui.dp(activity, 8);
            statsLp.gravity = Gravity.CENTER_VERTICAL;
            meta.addView(stats, statsLp);

            LinearLayout.LayoutParams metaLp = Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            metaLp.topMargin = Ui.dp(activity, 6);
            middle.addView(meta, metaLp);
            card.addView(middle, new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

            // Right: the install action.
            LinearLayout right = Ui.column(activity, 0);
            right.setGravity(Gravity.CENTER_VERTICAL);
            TextView install = ModeSelectView.pillButton(activity, "Install",
                    theme.primaryContainer, theme.onPrimaryContainer, 20);
            install.setTextSize(13);
            right.addView(install, new LinearLayout.LayoutParams(
                    Ui.dp(activity, 108), Ui.dp(activity, 44)));
            install.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    // An FTB pack installs through the desktop launcher's
                    // .ftbpack flow, which this bridge does not serve: say
                    // so, rather than create an empty instance that looks
                    // like the pack.
                    if ("FTB".equalsIgnoreCase(item.optString("source", ""))) {
                        paintNotice("FTB packs install from the desktop launcher for now.", 2);
                        return;
                    }
                    // The desktop's split: everything except modpacks opens
                    // the mod page (the provider's real files + the
                    // install-into-instance flow); modpacks keep the
                    // create-instance flow.
                    String kind = item.optString("kind", "Modpack");
                    if (!"Modpack".equalsIgnoreCase(kind)) {
                        shell.openModPage(item);
                    } else {
                        installItem(item);
                    }
                }
            });
            right.addView(Ui.text(activity,
                    item.optString("source", "") + " \u00B7 " + item.optString("kind", ""),
                    10, theme.onSurfaceFaint, false), new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            card.addView(right, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        /**
         * The desktop's card palette: ask the bridge for the cached
         * icon's dominant color, then wash the card surface and the
         * icon square (both translucent, so dark and light themes stay
         * readable). No color / no icon — the theme surfaces stay.
         */
        private void tintCardFromIcon(final LinearLayout card, final ImageView icon,
                                      final String url) {
            if (url == null || url.isEmpty()) {
                return;
            }
            FolaApp.get().worker(new Runnable() {
                @Override
                public void run() {
                    String hex = "";
                    try {
                        JSONObject color = new JSONObject(
                                Launcher.catalogDominantIconColor(url));
                        hex = color.optString("hex", "");
                    } catch (Exception ignored) {
                        // no color — the theme surfaces stay
                    }
                    if (hex.isEmpty()) {
                        return;
                    }
                    try {
                        final int accent = Color.parseColor(hex);
                        final int surface = FolaApp.get().theme().surface;
                        FolaApp.get().ui(new Runnable() {
                            @Override
                            public void run() {
                                if (card.getParent() == null) {
                                    return;
                                }
                                card.setBackground(Ui.rounded(activity,
                                        blend(surface, accent, 0x12), 22));
                                icon.setBackground(Ui.rounded(activity,
                                        blend(surface, accent, 0x55), 14));
                            }
                        });
                    } catch (IllegalArgumentException badHex) {
                        // undecodable — keep the theme surfaces
                    }
                }
            });
        }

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
                        // no icon — the fallback tile stays
                    }
                    if (path == null || path.isEmpty()) {
                        return;
                    }
                    final Bitmap bitmap = BitmapFactory.decodeFile(path);
                    if (bitmap == null) {
                        return;
                    }
                    FolaApp.get().ui(new Runnable() {
                        @Override
                        public void run() {
                            icon.setImageBitmap(bitmap);
                        }
                    });
                }
            });
        }

        private void installItem(JSONObject item) {
            JSONArray versions = item.optJSONArray("versions");
            String gameVersion = versions != null && versions.length() > 0
                    ? versions.optString(0) : "";
            try {
                JSONObject cfg = new JSONObject();
                cfg.put("name", item.optString("title", "Instance"));
                cfg.put("engine", "java");
                cfg.put("loader", primaryLoader(item));
                cfg.put("game_version", gameVersion);
                cfg.put("loader_version", "");
                cfg.put("icon_bg", "#6750A4");
                cfg.put("icon_symbol",
                        "modpack".equalsIgnoreCase(item.optString("kind"))
                                ? "inventory_2" : "extension");
                final String cfgJson = cfg.toString();
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.instanceCreate(cfgJson);
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        try {
                            JSONObject parsed = raw == null
                                    ? new JSONObject() : new JSONObject(raw);
                            if (parsed.optBoolean("ok")) {
                                paintNotice("Created instance "
                                        + item.optString("title", "") + ".", 1);
                            } else {
                                paintNotice(parsed.optString("error",
                                        "Could not create the instance."), 2);
                            }
                        } catch (Exception e) {
                            paintNotice("Could not create the instance.", 2);
                        }
                    }
                });
            } catch (Exception e) {
                paintNotice("Could not create the instance.", 2);
            }
        }

        /** The desktop's primary_loader(): the first loader of the item. */
        private String primaryLoader(JSONObject item) {
            JSONArray categories = item.optJSONArray("categories");
            if (categories != null) {
                for (int i = 0; i < categories.length(); i++) {
                    String cat = categories.optString(i, "");
                    if ("fabric".equalsIgnoreCase(cat) || "quilt".equalsIgnoreCase(cat)
                            || "neoforge".equalsIgnoreCase(cat) || "forge".equalsIgnoreCase(cat)) {
                        String cased = cat.toLowerCase();
                        return Character.toUpperCase(cased.charAt(0)) + cased.substring(1);
                    }
                }
            }
            return "Vanilla";
        }
    }
}
