package org.fola.folamc.ui;

import android.app.Activity;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.PopupWindow;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.dialogs.JavaPickerDialog;
import org.fola.folamc.ui.dialogs.PreparingDialog;
import org.json.JSONArray;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;

/**
 * The Instances tab (desktop plan §3–§5, nightly-1/3): one section per
 * group folder under {@code java/instances/} (collapsible headers with
 * member counts, persisted order + collapse state through the bridge),
 * the bottom "No group" section, the tile grid, and the instance details
 * view a plain tile click opens (§6) — the same swap the desktop does on
 * its nav index 1.
 *
 * Touch replaces the desktop's pointer drag (stated deviation): a
 * long-press opens the tile menu (Open, Move to group ▸, Move up, Move
 * down, Delete) and the group menu (Collapse / Expand, Move up, Move
 * down, Delete group) — the same persisted operations the desktop's
 * drop targets perform.
 */
public final class InstancesTab extends FrameLayout {

    private final Activity activity;
    private final MainView shell;
    private DeviceProfile profile;

    private LinearLayout list;
    private TextView countLabel;
    private TextView notice;
    private InstanceDetailsView details;

    // The last tiles payload, kept so the details view can resolve a rel.
    private JSONArray tiles = new JSONArray();
    private JSONObject layout;
    private int columns = 2;

    /** Legacy constructor kept for existing callers/harnesses. */
    public InstancesTab(Activity activity, MainView shell, boolean wide) {
        this(activity, shell, DeviceProfile.of(activity.getResources()));
        columns = wide ? 4 : 2;
    }

    public InstancesTab(Activity activity, MainView shell, DeviceProfile profile) {
        super(activity);
        this.activity = activity;
        this.shell = shell;
        this.profile = profile != null ? profile : DeviceProfile.of(activity.getResources());
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        // The device flow: phones two tiles per row, tablets more.
        columns = this.profile.instanceGridColumns();
        build();
    }

    /**
     * Re-flow the grid + chrome on rotation/fold/resize while keeping the
     * loaded tiles, group state and any open details view.
     */
    public void applyProfile(DeviceProfile newProfile) {
        if (newProfile == null) {
            return;
        }
        this.profile = newProfile;
        columns = profile.instanceGridColumns();
        if (details != null) {
            details.applyProfile(newProfile);
            return;
        }
        removeAllViews();
        build();
        if (layout != null || tiles.length() > 0) {
            paint(layout);
        } else {
            reload();
        }
    }

    private void build() {
        FolaTheme.Spec theme = FolaApp.get().theme();
        setBackgroundColor(theme.background);

        LinearLayout content = Ui.column(activity, 0);
        // Match the other tabs: 24dp sides (Home, Skins, Placeholder all use
        // 24; this screen alone used 20, so its content did not line up with
        // the rest of the shell) and a normal bottom inset. The 88dp that was
        // here double-counted the navigation bar: contentFrame is a sibling
        // of that bar, so content already ends above it, and the extra 64dp
        // showed up as a dead band under the instance grid.
        int hpad = Ui.dp(activity, profile.pageSidePaddingDp(24));
        SafeInsets.pad(content, hpad, Ui.dp(activity, 20), hpad, Ui.dp(activity, 24),
                SafeInsets.SIDES | (profile.useNavigationRail() ? SafeInsets.BOTTOM : 0));

        LinearLayout header = Ui.row(activity);
        android.widget.ImageView mark = new android.widget.ImageView(activity);
        mark.setImageResource(R.drawable.ic_folder);
        mark.setColorFilter(theme.onSurfaceVariant);
        header.addView(mark, new LinearLayout.LayoutParams(
                Ui.dp(activity, 22), Ui.dp(activity, 22)));
        TextView title = Ui.text(activity, "Instances", 20, theme.onBackground, true);
        LinearLayout.LayoutParams titleLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        titleLp.leftMargin = Ui.dp(activity, 10);
        header.addView(title, titleLp);
        countLabel = Ui.text(activity, "(0)", 14, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams countLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        countLp.leftMargin = Ui.dp(activity, 6);
        header.addView(countLabel, countLp);

        View spring = new View(activity);
        header.addView(spring, new LinearLayout.LayoutParams(0, 1, 1f));

        TextView createGroup = ModeSelectView.pillButton(activity, "Create group",
                theme.secondaryContainer, theme.onSecondaryContainer, 22);
        header.addView(createGroup, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 40)));
        createGroup.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                createGroup();
            }
        });
        content.addView(header, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        notice = Ui.text(activity, "", 12, theme.primary, false);
        notice.setVisibility(View.GONE);
        content.addView(notice, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        list = Ui.column(activity, 0);
        LinearLayout.LayoutParams listLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(listLp, activity, 0, 12, 0, 0);
        content.addView(list, listLp);

        android.widget.ScrollView scroll = new android.widget.ScrollView(activity);
        scroll.addView(content, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        addView(scroll, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    /** Reload through the bridge: tiles + the persisted layout. */
    public void reload() {
        if (details != null) {
            details.reload();
            return;
        }
        FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
            @Override
            public JSONObject run() throws Exception {
                return new JSONObject()
                        .put("tiles", new JSONObject(Launcher.instancesListTiles())
                                .optJSONArray("tiles"))
                        .put("layout", new JSONObject(Launcher.layoutGet()));
            }
        }, new FolaApp.Ui<JSONObject>() {
            @Override
            public void onUi(JSONObject payload) {
                tiles = payload.optJSONArray("tiles") == null
                        ? new JSONArray() : payload.optJSONArray("tiles");
                layout = payload.optJSONObject("layout");
                paint(layout);
            }
        });
    }

    /** Paint the group sections + the No group section (desktop order). */
    private void paint(JSONObject layout) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        list.removeAllViews();

        // slug → tile (the layout order keys by slug, the desktop's model).
        LinkedHashMap<String, JSONObject> bySlug = new LinkedHashMap<String, JSONObject>();
        LinkedHashMap<String, Integer> groupCounts = new LinkedHashMap<String, Integer>();
        ArrayList<String> diskGroups = new ArrayList<String>();
        for (int i = 0; i < tiles.length(); i++) {
            JSONObject tile = tiles.optJSONObject(i);
            if (tile == null) {
                continue;
            }
            String rel = tile.optString("rel", "");
            String slug = rel.contains("/")
                    ? rel.substring(rel.lastIndexOf('/') + 1) : rel;
            bySlug.put(slug, tile);
            String group = Ui.textOrEmpty(tile, "group", "");
            if (!group.isEmpty()) {
                groupCounts.put(group, groupCounts.containsKey(group)
                        ? groupCounts.get(group) + 1 : 1);
                if (!diskGroups.contains(group)) {
                    diskGroups.add(group);
                }
            }
        }

        // Group display order: the persisted layout first, new folders after.
        ArrayList<String> orderedGroups = new ArrayList<String>();
        if (layout != null) {
            JSONArray groups = layout.optJSONArray("groups");
            if (groups != null) {
                for (int i = 0; i < groups.length(); i++) {
                    JSONObject group = groups.optJSONObject(i);
                    if (group == null) {
                        continue;
                    }
                    String name = group.optString("name", "");
                    if (diskGroups.contains(name)) {
                        orderedGroups.add(name);
                    }
                }
            }
        }
        java.util.Collections.sort(diskGroups);
        for (String name : diskGroups) {
            if (!orderedGroups.contains(name)) {
                orderedGroups.add(name);
            }
        }

        countLabel.setText("(" + bySlug.size() + ")");

        // The persisted display order of tiles (pruned in memory).
        ArrayList<String> order = new ArrayList<String>();
        if (layout != null) {
            JSONArray orderJson = layout.optJSONArray("order");
            if (orderJson != null) {
                for (int i = 0; i < orderJson.length(); i++) {
                    String slug = orderJson.optString(i, "");
                    if (bySlug.containsKey(slug)) {
                        order.add(slug);
                    }
                }
            }
        }
        for (String slug : bySlug.keySet()) {
            if (!order.contains(slug)) {
                order.add(slug);
            }
        }

        LinkedHashMap<String, Boolean> collapsed = new LinkedHashMap<String, Boolean>();
        if (layout != null) {
            JSONArray groups = layout.optJSONArray("groups");
            if (groups != null) {
                for (int i = 0; i < groups.length(); i++) {
                    JSONObject group = groups.optJSONObject(i);
                    if (group != null) {
                        collapsed.put(group.optString("name", ""),
                                group.optBoolean("collapsed", false));
                    }
                }
            }
        }

        for (final String group : orderedGroups) {
            List<String> members = membersInOrder(order, bySlug, group);
            boolean isCollapsed = Boolean.TRUE.equals(collapsed.get(group));
            list.addView(groupHeader(theme, group, members.size(), isCollapsed, !orderedGroups.isEmpty()));
            if (!isCollapsed) {
                addTileGrid(theme, members, bySlug, group);
            }
        }

        List<String> groupless = membersInOrder(order, bySlug, "");
        list.addView(groupHeader(theme, "No group", groupless.size(), false, true));
        addTileGrid(theme, groupless, bySlug, "");

        if (bySlug.isEmpty()) {
            list.addView(Ui.text(activity,
                    "No instances yet \u2014 create one from Home, or install from Discover.",
                    13, theme.onSurfaceVariant, false), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        Motion.stagger(list, 40);
    }

    /** The member slugs of one group ("" = No group), in display order. */
    private List<String> membersInOrder(ArrayList<String> order,
                                        LinkedHashMap<String, JSONObject> bySlug,
                                        String group) {
        List<String> out = new ArrayList<String>();
        for (String slug : order) {
            JSONObject tile = bySlug.get(slug);
            if (tile == null) {
                continue;
            }
            String tileGroup = Ui.textOrEmpty(tile, "group", "");
            if (group.isEmpty() ? tileGroup.isEmpty() : group.equals(tileGroup)) {
                out.add(slug);
            }
        }
        return out;
    }

    /** One section header: folder glyph, name, member count, chevron. */
    private LinearLayout groupHeader(final FolaTheme.Spec theme, final String group,
                                     final int members, final boolean collapsed,
                                     final boolean menuAllowed) {
        LinearLayout header = Ui.row(activity);
        int pad = Ui.dp(activity, 10);
        header.setPadding(pad, pad, pad, pad);
        header.setBackground(Ui.ripple(activity, theme.surfaceLow, Ui.R_ROW));

        android.widget.ImageView chevron = new android.widget.ImageView(activity);
        chevron.setImageResource(collapsed
                ? R.drawable.ic_expand_more : R.drawable.ic_expand_less);
        chevron.setColorFilter(theme.onSurfaceVariant);
        header.addView(chevron, new LinearLayout.LayoutParams(
                Ui.dp(activity, 20), Ui.dp(activity, 20)));

        // The name takes the row's spare width and clips at its end, so a
        // long group name never pushes the count off the header.
        TextView name = Ui.text(activity, group, 15, theme.onBackground, true);
        Ui.ellipsis(name);
        LinearLayout.LayoutParams nameLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        nameLp.leftMargin = Ui.dp(activity, 8);
        header.addView(name, nameLp);

        TextView count = Ui.text(activity,
                members == 1 ? "1 instance" : members + " instances",
                12, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams countLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        countLp.leftMargin = Ui.dp(activity, 10);
        header.addView(count, countLp);

        header.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.groupToggleCollapse(group);
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        reload();
                    }
                });
            }
        });
        if (menuAllowed) {
            header.setOnLongClickListener(new View.OnLongClickListener() {
                @Override
                public boolean onLongClick(View v) {
                    showGroupMenu(header, group, collapsed);
                    return true;
                }
            });
        }
        return header;
    }

    /** The tile grid for one section (columns flow with the device). */
    private void addTileGrid(FolaTheme.Spec theme, List<String> members,
                             LinkedHashMap<String, JSONObject> bySlug, String group) {
        LinearLayout grid = Ui.column(activity, 0);
        LinearLayout.LayoutParams gridLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(gridLp, activity, 0, 2, 0, 10);
        list.addView(grid, gridLp);

        if (members.isEmpty()) {
            TextView empty = Ui.text(activity,
                    group.isEmpty()
                            ? "Instances without a group land here."
                            : "Drag tiles in from their menu \u2014 Move to group.",
                    12, theme.onSurfaceFaint, false);
            int pad = Ui.dp(activity, 10);
            empty.setPadding(pad, pad, pad, pad);
            grid.addView(empty, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return;
        }

        LinearLayout row = null;
        int gap = Ui.dp(activity, profile.gridGapDp());
        for (int i = 0; i < members.size(); i++) {
            if (i % columns == 0) {
                row = Ui.row(activity);
                grid.addView(row, Ui.linear(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            }
            JSONObject tile = bySlug.get(members.get(i));
            LinearLayout.LayoutParams tileLp = new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            tileLp.rightMargin = (i % columns) == columns - 1 ? 0 : gap;
            tileLp.topMargin = i >= columns ? gap : 0;
            row.addView(tileView(theme, tile), tileLp);
        }
    }

    /** One tile: icon seed, name, loader · version, prepared status. */
    private LinearLayout tileView(final FolaTheme.Spec theme, final JSONObject tile) {
        final JSONObject cfg = tile.optJSONObject("cfg") == null
                ? new JSONObject() : tile.optJSONObject("cfg");
        final String rel = tile.optString("rel", "");
        final String slug = rel.contains("/")
                ? rel.substring(rel.lastIndexOf('/') + 1) : rel;

        LinearLayout card = Ui.column(activity, 0);
        card.setBackground(Ui.ripple(activity, theme.surface, 16));
        int pad = Ui.dp(activity, 12);
        card.setPadding(pad, pad, pad, pad);

        int bg = FolaTheme.parseHex(cfg.optString("icon_bg", "#6750A4"), 0xFF6750A4);
        FrameLayout iconTile = new FrameLayout(activity);
        iconTile.setBackground(Ui.rounded(activity, bg, 13));
        android.widget.ImageView symbol = new android.widget.ImageView(activity);
        symbol.setImageResource(R.drawable.ic_deployed_code);
        symbol.setColorFilter(0xFF211A2E);
        iconTile.addView(symbol, new FrameLayout.LayoutParams(
                Ui.dp(activity, 19), Ui.dp(activity, 19), Gravity.CENTER));
        card.addView(iconTile, new LinearLayout.LayoutParams(
                Ui.dp(activity, 36), Ui.dp(activity, 36)));

        TextView name = Ui.text(activity, cfg.optString("name", slug),
                14, theme.onBackground, true);
        name.setSingleLine(true);
        name.setEllipsize(android.text.TextUtils.TruncateAt.END);
        LinearLayout.LayoutParams nameLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        nameLp.topMargin = Ui.dp(activity, 8);
        card.addView(name, nameLp);

        card.addView(Ui.text(activity,
                cfg.optString("loader", "Vanilla") + " \u00B7 "
                        + cfg.optString("game_version", ""),
                11, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout status = Ui.row(activity);
        View dot = new View(activity);
        boolean prepared = cfg.optBoolean("prepared", true);
        dot.setBackground(Ui.dot(activity,
                prepared ? theme.primary : theme.error, Ui.dp(activity, 7)));
        status.addView(dot, new LinearLayout.LayoutParams(
                Ui.dp(activity, 7), Ui.dp(activity, 7)));
        TextView statusText = Ui.text(activity, prepared ? "Ready" : "Not prepared",
                10, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams statusTextLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        statusTextLp.leftMargin = Ui.dp(activity, 5);
        status.addView(statusText, statusTextLp);
        LinearLayout.LayoutParams statusLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        statusLp.topMargin = Ui.dp(activity, 5);
        card.addView(status, statusLp);

        card.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                openDetails(tile);
            }
        });
        card.setOnLongClickListener(new View.OnLongClickListener() {
            @Override
            public boolean onLongClick(View v) {
                showTileMenu(card, tile);
                return true;
            }
        });
        return card;
    }

    // ----------------------------------------------------------------
    // The long-press menus (the touch replacement for the pointer drag)

    /** The tile menu: Open, Move to group ▸ (its own popup), reorder, delete. */
    private void showTileMenu(View anchor, final JSONObject tile) {
        final String rel = tile.optString("rel", "");
        final String slug = rel.contains("/")
                ? rel.substring(rel.lastIndexOf('/') + 1) : rel;
        List<String> labels = new ArrayList<String>();
        labels.add("Open");
        labels.add("Move to group \u2026");
        labels.add("Move up");
        labels.add("Move down");
        labels.add("Delete");
        showMenu(anchor, labels, new MenuPick() {
            @Override
            public void onPick(int index) {
                if (index == 0) {
                    openDetails(tile);
                } else if (index == 1) {
                    showMoveToGroupMenu(anchor, tile);
                } else if (index == 2) {
                    moveTile(slug, -1);
                } else if (index == 3) {
                    moveTile(slug, 1);
                } else if (index == 4) {
                    FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                        @Override
                        public String run() throws Exception {
                            return Launcher.tileDelete(rel);
                        }
                    }, new FolaApp.Ui<String>() {
                        @Override
                        public void onUi(String raw) {
                            showNotice(raw);
                            reload();
                        }
                    });
                }
            }
        });
    }

    /** The Move-to-group submenu: every group + No group. */
    private void showMoveToGroupMenu(View anchor, final JSONObject tile) {
        final String rel = tile.optString("rel", "");
        List<String> labels = new ArrayList<String>();
        final List<String> groups = new ArrayList<String>();
        for (int i = 0; i < tiles.length(); i++) {
            JSONObject other = tiles.optJSONObject(i);
            if (other == null) {
                continue;
            }
            String group = Ui.textOrEmpty(other, "group", "");
            if (!group.isEmpty() && !groups.contains(group)) {
                groups.add(group);
                labels.add(group);
            }
        }
        labels.add("No group");
        showMenu(anchor, labels, new MenuPick() {
            @Override
            public void onPick(int index) {
                final String target = index < groups.size()
                        ? groups.get(index) : null;
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.tileMoveToGroup(rel,
                                target == null ? "null"
                                        : JSONObject.quote(target));
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        showNotice(raw);
                        reload();
                        if (shell != null) {
                            shell.refreshHome();
                        }
                    }
                });
            }
        });
    }

    /** Reorder a tile: Move up (-1) / Move down (+1) inside its section. */
    private void moveTile(final String slug, final int direction) {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                // The layout's global order + this tile's section decide the
                // neighbour; the bridge's move_before snaps onto it.
                JSONObject layout = new JSONObject(Launcher.layoutGet());
                JSONArray order = layout.optJSONArray("order");
                JSONObject tilesPayload = new JSONObject(Launcher.instancesListTiles());
                JSONArray allTiles = tilesPayload.optJSONArray("tiles");
                String group = "";
                for (int i = 0; i < allTiles.length(); i++) {
                    JSONObject t = allTiles.optJSONObject(i);
                    String rel = t == null ? "" : t.optString("rel", "");
                    String s = rel.contains("/")
                            ? rel.substring(rel.lastIndexOf('/') + 1) : rel;
                    if (s.equals(slug)) {
                        group = Ui.textOrEmpty(t, "group", "");
                        break;
                    }
                }
                java.util.ArrayList<String> members = new java.util.ArrayList<String>();
                if (order != null) {
                    for (int i = 0; i < order.length(); i++) {
                        members.add(order.optString(i, ""));
                    }
                }
                // Append slugs the order does not know yet, then find the
                // neighbour inside the same section.
                for (int i = 0; i < allTiles.length(); i++) {
                    JSONObject t = allTiles.optJSONObject(i);
                    String rel = t == null ? "" : t.optString("rel", "");
                    String s = rel.contains("/")
                            ? rel.substring(rel.lastIndexOf('/') + 1) : rel;
                    if (!members.contains(s)) {
                        members.add(s);
                    }
                }
                java.util.ArrayList<String> section = new java.util.ArrayList<String>();
                for (String candidate : members) {
                    for (int i = 0; i < allTiles.length(); i++) {
                        JSONObject t = allTiles.optJSONObject(i);
                        String rel = t == null ? "" : t.optString("rel", "");
                        String s = rel.contains("/")
                                ? rel.substring(rel.lastIndexOf('/') + 1) : rel;
                        String g = t == null ? "" : Ui.textOrEmpty(t, "group", "");
                        if (s.equals(candidate) && g.equals(group)) {
                            section.add(candidate);
                            break;
                        }
                    }
                }
                int at = section.indexOf(slug);
                int neighbour = at + direction;
                if (at < 0 || neighbour < 0 || neighbour >= section.size()) {
                    return new JSONObject().put("ok", true).toString();
                }
                String target = direction < 0
                        ? section.get(neighbour)          // move before the previous member
                        : section.get(at);                // the next member snaps before me
                String mover = direction < 0 ? slug : section.get(neighbour);
                return Launcher.tileMoveBefore(mover, target);
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                reload();
            }
        });
    }

    /** The group menu: collapse state, reorder, delete (§ desktop group ops). */
    private void showGroupMenu(View anchor, final String group, final boolean collapsed) {
        List<String> labels = new ArrayList<String>();
        labels.add(collapsed ? "Expand" : "Collapse");
        labels.add("Move up");
        labels.add("Move down");
        labels.add("Delete group");
        showMenu(anchor, labels, new MenuPick() {
            @Override
            public void onPick(final int index) {
                if (index == 0) {
                    FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                        @Override
                        public String run() throws Exception {
                            return Launcher.groupToggleCollapse(group);
                        }
                    }, new FolaApp.Ui<String>() {
                        @Override
                        public void onUi(String raw) {
                            reload();
                        }
                    });
                    return;
                }
                if (index == 3) {
                    FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                        @Override
                        public String run() throws Exception {
                            return Launcher.groupDelete(group);
                        }
                    }, new FolaApp.Ui<String>() {
                        @Override
                        public void onUi(String raw) {
                            showNotice(raw);
                            reload();
                        }
                    });
                    return;
                }
                // Move up / down: reorder the persisted group list with this
                // group shifted one slot (the Edit-Group-List equivalent).
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        JSONArray groups = new JSONObject(Launcher.layoutGet())
                                .optJSONArray("groups");
                        java.util.ArrayList<String> names = new java.util.ArrayList<String>();
                        if (groups != null) {
                            for (int i = 0; i < groups.length(); i++) {
                                names.add(groups.optJSONObject(i).optString("name", ""));
                            }
                        }
                        int at = names.indexOf(group);
                        int other = at + (index == 1 ? -1 : 1);
                        if (at >= 0 && other >= 0 && other < names.size()) {
                            String swap = names.get(other);
                            names.set(other, group);
                            names.set(at, swap);
                        }
                        JSONArray arr = new JSONArray();
                        for (String name : names) {
                            arr.put(name);
                        }
                        return Launcher.groupReorder(arr.toString());
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        reload();
                    }
                });
            }
        });
    }

    private void createGroup() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        final android.app.Dialog dialog = new android.app.Dialog(activity,
                android.R.style.Theme_Material_NoActionBar);
        dialog.requestWindowFeature(Window.FEATURE_NO_TITLE);
        LinearLayout root = Ui.column(activity, theme.background);
        root.addView(Ui.text(activity, "Create group", 18, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        final android.widget.EditText field = new android.widget.EditText(activity);
        field.setHint("Group name");
        Ui.size(field, 14);
        field.setTextColor(theme.onBackground);
        field.setHintTextColor(theme.onSurfaceFaint);
        field.setBackground(Ui.outlinedField(activity, theme.surface,
                theme.outlineVariant, 14));
        field.setSingleLine(true);
        int gpad = Ui.dp(activity, 12);
        field.setPadding(gpad, Ui.dp(activity, 10), gpad, Ui.dp(activity, 10));
        LinearLayout.LayoutParams fieldLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(fieldLp, activity, 0, 12, 0, 0);
        root.addView(field, fieldLp);
        LinearLayout actions = Ui.row(activity);
        LinearLayout.LayoutParams actionsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(actionsLp, activity, 0, 12, 0, 0);
        root.addView(actions, actionsLp);
        TextView cancel = org.fola.folamc.ui.dialogs.Dialogs.pill(activity, "Cancel",
                theme.surfaceHigh, theme.onBackground, Ui.R_ROW, 44);
        actions.addView(cancel, new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        final TextView create = org.fola.folamc.ui.dialogs.Dialogs.pill(activity, "Create",
                theme.primary, theme.onPrimary, Ui.R_ROW, 44);
        actions.addView(create, new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        cancel.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                dialog.dismiss();
            }
        });
        create.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                final String name = field.getText().toString().trim();
                if (name.isEmpty() || name.equals(".") || name.equals("..")
                        || name.contains("/") || name.contains("\\")) {
                    return;
                }
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.groupCreate(name);
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        showNotice(raw);
                        dialog.dismiss();
                        reload();
                    }
                });
            }
        });
        dialog.setContentView(org.fola.folamc.ui.dialogs.Dialogs.card(activity, root));
        org.fola.folamc.ui.dialogs.Dialogs.frame(dialog, root, activity, 380);
        dialog.show();
    }

    // ----------------------------------------------------------------
    // Details hosting (the desktop nav-1 swap)

    /** A plain tile click (or the menu's Open) swaps in the details view. */
    void openDetails(JSONObject tile) {
        details = new InstanceDetailsView(activity, shell, tile, new Runnable() {
            @Override
            public void run() {
                // The list must come back too: closeDetails() rebuilds it
                // (nulling the field alone repainted a detached list).
                closeDetails();
            }
        }, profile);
        removeAllViews();
        addView(details, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        Motion.screenIn(details, true);
    }

    /** Route from Home cards / the shell by rel. */
    boolean openDetailsByRel(String rel) {
        for (int i = 0; i < tiles.length(); i++) {
            JSONObject tile = tiles.optJSONObject(i);
            if (tile != null && rel.equals(tile.optString("rel", ""))) {
                openDetails(tile);
                return true;
            }
        }
        // The tiles cache may be stale — reload and retry once.
        reload();
        return false;
    }

    /** The details view currently hosted on this tab, if any. */
    public InstanceDetailsView getViewDetails() {
        return details;
    }

    /** Back to the group list (the details view's own back button too). */
    void closeDetails() {
        if (details == null) {
            return;
        }
        final InstanceDetailsView leaving = details;
        details = null;
        Motion.fadeOut(leaving, new Runnable() {
            @Override
            public void run() {
                if (leaving.getParent() == InstancesTab.this) {
                    removeView(leaving);
                }
            }
        });
        rebuildList();
    }

    /** Rebuild the list view after the details view leaves. */
    private void rebuildList() {
        removeAllViews();
        build();
        reload();
    }

    // ----------------------------------------------------------------
    // Shared menu + notice plumbing

    private interface MenuPick {
        void onPick(int index);
    }

    /** The anchored popup menu (the account-menu pattern, generalized). */
    private void showMenu(View anchor, List<String> labels, final MenuPick pick) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout menu = Ui.column(activity, 0);
        menu.setBackground(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        int pad = Ui.dp(activity, 8);
        menu.setPadding(pad, pad, pad, pad);
        for (int i = 0; i < labels.size(); i++) {
            final int index = i;
            LinearLayout row = Ui.row(activity);
            row.setPadding(pad, pad, pad, pad);
            row.setBackground(Ui.ripple(activity, theme.surfaceHigh, Ui.R_ROW));
            TextView label = Ui.text(activity, labels.get(i), 14,
                    "Delete".equals(labels.get(i)) ? theme.error : theme.onBackground,
                    !"Delete".equals(labels.get(i)));
            row.addView(label, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            row.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    pick.onPick(index);
                }
            });
            menu.addView(row, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
        int[] pos = new int[2];
        anchor.getLocationInWindow(pos);
        PopupWindow popup = new PopupWindow(menu,
                Ui.dp(activity, profile.menuWidthDp(240)),
                ViewGroup.LayoutParams.WRAP_CONTENT, true);
        popup.setBackgroundDrawable(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        popup.setOutsideTouchable(true);
        popup.showAtLocation(this, Gravity.NO_GRAVITY,
                Ui.clampPopupX(anchor, Ui.dp(activity, profile.menuWidthDp(240)),
                        Ui.dp(activity, 8)),
                pos[1] + anchor.getHeight() + Ui.dp(activity, 4));
        Motion.springIn(menu);
    }

    /** The bridge's notice line, surfaced under the header for a few seconds. */
    void showNotice(String raw) {
        JSONObject parsed = raw == null ? new JSONObject() : parse(raw);
        String text = parsed.optBoolean("ok")
                ? parsed.optString("notice", "") : parsed.optString("error", "");
        if (text.isEmpty()) {
            return;
        }
        final FolaTheme.Spec theme = FolaApp.get().theme();
        notice.setTextColor(parsed.optBoolean("ok") ? theme.primary : theme.error);
        notice.setText(text);
        notice.setVisibility(View.VISIBLE);
        notice.removeCallbacks(hideNotice);
        notice.postDelayed(hideNotice, 3200);
    }

    private final Runnable hideNotice = new Runnable() {
        @Override
        public void run() {
            notice.setVisibility(View.GONE);
        }
    };

    private static JSONObject parse(String raw) {
        try {
            return new JSONObject(raw);
        } catch (Exception e) {
            return new JSONObject();
        }
    }
}
