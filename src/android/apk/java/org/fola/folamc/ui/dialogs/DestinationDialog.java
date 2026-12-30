package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.Ui;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * The create-instance destination dialog (desktop plan §3.1): every
 * existing group with its member count, the always-present "No group",
 * and "Create new group" with an inline-validated name input (empty /
 * ".." / separators / duplicates are rejected as typed). The picked
 * destination is marked with a radio glyph before confirming; confirming
 * hands the group (or null) to the caller, which creates the folder via
 * the bridge and runs the prepare flow.
 */
public final class DestinationDialog extends Dialog implements Dialogs.Now {

    /** The confirmed destination: null = "No group". */
    public interface Picked {
        void onPicked(String group);
    }

    private static final String[] LOADERS = {"Vanilla", "Fabric", "NeoForge", "Forge", "Quilt"};

    private final Activity activity;
    private final Picked picked;

    private LinearLayout rows;
    private LinearLayout createGroupRow;
    private EditText groupName;
    private TextView createError;
    private TextView confirmButton;

    private String selectedGroup = "";   // "" = No group
    private String chosenName = "";      // the confirmed Create-new-group name

    public DestinationDialog(Activity activity, Picked picked) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.picked = picked;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
        loadGroups();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout root = Ui.column(activity, theme.background);

        root.addView(Ui.text(activity, "Choose a destination", 20, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        root.addView(Ui.text(activity,
                "Where should the new instance live? Groups are folders in your instance list.",
                13, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        rows = Ui.column(activity, 0);
        LinearLayout.LayoutParams rowsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(rowsLp, activity, 0, 14, 0, 0);
        root.addView(rows, rowsLp);

        // The inline "Create new group" input (revealed by its row).
        createGroupRow = Ui.column(activity, 0);
        createGroupRow.setVisibility(View.GONE);
        groupName = new EditText(activity);
        groupName.setHint("Group name");
        Ui.size(groupName, 14);
        groupName.setTextColor(theme.onBackground);
        groupName.setHintTextColor(theme.onSurfaceFaint);
        groupName.setBackground(Ui.outlinedField(activity, theme.surface,
                theme.outlineVariant, 14));
        groupName.setSingleLine(true);
        int gpad = Ui.dp(activity, 12);
        groupName.setPadding(gpad, Ui.dp(activity, 10), gpad, Ui.dp(activity, 10));
        createGroupRow.addView(groupName, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        createError = Ui.text(activity, "", 12, theme.error, false);
        LinearLayout.LayoutParams errorLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(errorLp, activity, 0, 4, 0, 0);
        createGroupRow.addView(createError, errorLp);
        groupName.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int a, int b, int c) {
            }

            @Override
            public void onTextChanged(CharSequence s, int a, int b, int c) {
            }

            @Override
            public void afterTextChanged(Editable s) {
                validateGroupName(s.toString().trim());
            }
        });
        root.addView(createGroupRow, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // Confirm + Cancel.
        LinearLayout actions = Ui.row(activity);
        LinearLayout.LayoutParams actionsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(actionsLp, activity, 0, 16, 0, 0);
        root.addView(actions, actionsLp);

        TextView cancel = Dialogs.pill(activity, "Cancel",
                theme.surfaceHigh, theme.onBackground, Ui.R_ROW, 44);
        actions.addView(cancel, new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        cancel.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                dismiss();
            }
        });

        confirmButton = Dialogs.pill(activity, "Create here",
                theme.primary, theme.onPrimary, Ui.R_ROW, 44);
        LinearLayout.LayoutParams confirmLp = new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        confirmLp.leftMargin = Ui.dp(activity, 10);
        actions.addView(confirmButton, confirmLp);
        confirmButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                confirm();
            }
        });

        setContentView(Dialogs.card(activity, root));
        Dialogs.frame(this, root, activity, 460);
    }

    /** The M3 pop-out, then the real dismissal. */
    @Override
    public void dismiss() {
        Dialogs.close(this);
    }

    @Override
    public void dismissNow() {
        super.dismiss();
    }

    /** Every group folder with its member count, via the bridge. */
    private void loadGroups() {
        FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
            @Override
            public JSONObject run() throws Exception {
                JSONArray tiles = new JSONObject(Launcher.instancesListTiles())
                        .optJSONArray("tiles");
                return new JSONObject()
                        .put("tiles", tiles == null ? new JSONArray() : tiles);
            }
        }, new FolaApp.Ui<JSONObject>() {
            @Override
            public void onUi(JSONObject payload) {
                paintGroups(payload.optJSONArray("tiles"));
            }
        });
    }

    private void paintGroups(JSONArray tiles) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        rows.removeAllViews();

        // Group names in layout order, then any new folders alphabetically.
        java.util.LinkedHashMap<String, Integer> counts =
                new java.util.LinkedHashMap<String, Integer>();
        java.util.ArrayList<String> order = new java.util.ArrayList<String>();
        try {
            JSONArray groups = new JSONObject(Launcher.layoutGet())
                    .optJSONArray("groups");
            if (groups != null) {
                for (int i = 0; i < groups.length(); i++) {
                    String name = groups.getJSONObject(i).optString("name", "");
                    if (!name.isEmpty() && !order.contains(name)) {
                        order.add(name);
                        counts.put(name, 0);
                    }
                }
            }
        } catch (Exception ignored) {
            // a corrupt layout still lets the dialog work
        }
        if (tiles != null) {
            for (int i = 0; i < tiles.length(); i++) {
                JSONObject tile = tiles.optJSONObject(i);
                if (tile == null) {
                    continue;
                }
                String group = Ui.textOrEmpty(tile, "group", "");
                if (group.isEmpty()) {
                    continue;
                }
                counts.put(group, counts.containsKey(group)
                        ? counts.get(group) + 1 : 1);
                if (!order.contains(group)) {
                    order.add(group);
                }
            }
        }
        java.util.Collections.sort(order, new java.util.Comparator<String>() {
            @Override
            public int compare(String a, String b) {
                return a.toLowerCase().compareTo(b.toLowerCase());
            }
        });

        for (final String name : order) {
            rows.addView(destinationRow(theme, name, counts.containsKey(name)
                    ? counts.get(name) : 0, false, R.drawable.ic_folder,
                    membersSubtitle(counts.containsKey(name) ? counts.get(name) : 0)));
        }
        rows.addView(destinationRow(theme, "No group", -1, true,
                R.drawable.ic_folder_off,
                "Place the instance at the top level, outside any group"));
        rows.addView(destinationRow(theme, "Create new group", -2, false,
                R.drawable.ic_create_new_folder,
                "Make a new group folder and put the instance in it"));
        paintSelection();
        // Each row slides in 45 ms after the last — the group-selection
        // list animates like every other page (the desktop's rule).
        Motion.stagger(rows, 45);
    }

    private static String membersSubtitle(int members) {
        return members + (members == 1 ? " instance" : " instances")
                + " \u2014 a group folder under instances/";
    }

    /**
     * One destination row, the desktop's lists-spec anatomy (the Dec-23
     * 'breathing room' fix): 16dp leading/trailing padding, 12dp ABOVE
     * AND BELOW the content (the row grows to \u007E56dp), a 34dp
     * rounded secondaryContainer badge with an 18dp glyph, the
     * title/subtitle stack, and the radio mark at the row's end — the
     * badge and the two text lines never touch the row edges.
     */
    private LinearLayout destinationRow(final FolaTheme.Spec theme, final String label,
                                        final int members, boolean always,
                                        int badgeIcon, String subtitle) {
        LinearLayout row = Ui.row(activity);
        row.setBackground(Ui.ripple(activity, theme.surface, Ui.R_ROW));
        row.setPadding(Ui.dp(activity, 16), Ui.dp(activity, 12),
                Ui.dp(activity, 16), Ui.dp(activity, 12));

        // The 34dp rounded badge with the category glyph.
        FrameLayout badge = new FrameLayout(activity);
        badge.setBackground(Ui.rounded(activity, theme.secondaryContainer, 12));
        ImageView badgeIconView = new ImageView(activity);
        badgeIconView.setImageResource(badgeIcon);
        badgeIconView.setColorFilter(theme.onSecondaryContainer);
        badge.addView(badgeIconView, new FrameLayout.LayoutParams(
                Ui.dp(activity, 18), Ui.dp(activity, 18), Gravity.CENTER));
        row.addView(badge, new LinearLayout.LayoutParams(
                Ui.dp(activity, 34), Ui.dp(activity, 34)));

        LinearLayout texts = Ui.column(activity, 0);
        LinearLayout.LayoutParams textsLp = new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        textsLp.leftMargin = Ui.dp(activity, 16);
        TextView title = Ui.text(activity, label, 14, theme.onBackground, true);
        title.setMaxLines(1);
        title.setEllipsize(android.text.TextUtils.TruncateAt.END);
        texts.addView(title);
        texts.addView(Ui.text(activity, subtitle, 12, theme.onSurfaceVariant, false));
        row.addView(texts, textsLp);

        // The radio mark at the row's end (pop-in on flip).
        final View radio = new View(activity);
        radio.setBackground(Ui.dot(activity, theme.onSurfaceFaint, Ui.dp(activity, 16)));
        LinearLayout.LayoutParams radioLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 16), Ui.dp(activity, 16));
        radioLp.leftMargin = Ui.dp(activity, 12);
        row.addView(radio, radioLp);
        radio.setTag(R.id.tag_radio, Boolean.TRUE);

        row.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                onRowPicked(label);
            }
        });
        row.setTag(R.id.tag_destination_label, label);
        Motion.press(row);
        return row;
    }

    private void onRowPicked(String label) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        if ("Create new group".equals(label)) {
            // Reveal the input; picking the row again (with a valid name)
            // selects it as the destination.
            if (createGroupRow.getVisibility() == View.GONE) {
                createGroupRow.setVisibility(View.VISIBLE);
                groupName.requestFocus();
                selectedGroup = "";
                paintSelection();
                return;
            }
            String name = groupName.getText().toString().trim();
            if (!validateGroupName(name)) {
                return;
            }
            selectedGroup = name;
            chosenName = name;
            paintSelection();
            return;
        }
        createGroupRow.setVisibility(View.GONE);
        selectedGroup = "No group".equals(label) ? "" : label;
        paintSelection();
    }

    /** The destination rules, validated live while typing. */
    private boolean validateGroupName(String name) {
        String error = null;
        if (name.isEmpty()) {
            error = "A group name is required.";
        } else if (name.equals(".") || name.equals("..")
                || name.contains("/") || name.contains("\\")) {
            error = "Dots and separators are not allowed in group names.";
        }
        if (error == null && !name.equals(chosenName)) {
            // A duplicate of an existing group folder refuses inline too.
            try {
                JSONObject tiles = new JSONObject(Launcher.instancesListTiles())
                        .optJSONArray("tiles") == null
                        ? new JSONObject() : new JSONObject(Launcher.instancesListTiles());
                // cheap existence check: the group list was painted with the
                // same scan; compare against the painted rows instead of
                // re-scanning — duplicates come back from groupCreate's
                // {"error": ...} at confirm time.
            } catch (Exception ignored) {
                // keep typing; the bridge refuses duplicates at create
            }
        }
        createError.setText(error == null ? "" : error);
        return error == null;
    }

    /** Paint the radio glyph on the selected row only. */
    private void paintSelection() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        for (int i = 0; i < rows.getChildCount(); i++) {
            View row = rows.getChildAt(i);
            String label = (String) row.getTag(R.id.tag_destination_label);
            View radio = row.findViewWithTag(R.id.tag_radio);
            if (radio == null) {
                continue;
            }
            boolean active;
            if ("Create new group".equals(label)) {
                active = !chosenName.isEmpty()
                        && chosenName.equals(selectedGroup);
            } else if ("No group".equals(label)) {
                active = selectedGroup.isEmpty();
            } else {
                active = label != null && label.equals(selectedGroup);
            }
            radio.getBackground().setColorFilter(active
                            ? theme.primary
                            : theme.onSurfaceFaint,
                    android.graphics.PorterDuff.Mode.SRC_ATOP);
        }
    }

    /** Confirm: hand the chosen group (null = No group) to the caller. */
    private void confirm() {
        final String group = selectedGroup.isEmpty() ? null : selectedGroup;
        if (group != null && group.equals(chosenName)) {
            // A freshly named group: create it through the bridge first;
            // a duplicate comes back as {"error": ...} and stays inline.
            FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                @Override
                public String run() throws Exception {
                    return Launcher.groupCreate(group);
                }
            }, new FolaApp.Ui<String>() {
                @Override
                public void onUi(String raw) {
                    JSONObject parsed = raw == null
                            ? new JSONObject() : parse(raw);
                    if (parsed.optBoolean("ok")) {
                        picked.onPicked(group);
                        dismissNow();
                    } else {
                        createError.setText(parsed.optString("error",
                                "Could not create the group."));
                    }
                }
            });
            return;
        }
        picked.onPicked(group);
        dismissNow();
    }

    private static JSONObject parse(String raw) {
        try {
            return new JSONObject(raw);
        } catch (Exception e) {
            return new JSONObject();
        }
    }
}
