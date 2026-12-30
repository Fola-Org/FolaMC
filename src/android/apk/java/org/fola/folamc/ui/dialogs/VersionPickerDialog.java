package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.graphics.Color;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.BaseAdapter;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ListView;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.SafeInsets;
import org.fola.folamc.ui.Ui;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;

/**
 * The fullscreen version picker — the desktop's topmost layer: search,
 * release/snapshot filter chips (vanilla only), the cached Mojang list
 * with the kind labels, the check mark on the current choice.
 */
public final class VersionPickerDialog extends Dialog implements Dialogs.Now {

    /** Receives the chosen version id. */
    public interface Listener {
        void onVersionPicked(String versionId);
    }

    private final Activity activity;
    private final boolean vanilla;
    private final String current;
    private final Listener listener;

    private EditText search;
    private LinearLayout filterRow;
    private ListView list;
    private final List<JSONObject> versions = new ArrayList<JSONObject>();
    private final List<JSONObject> shown = new ArrayList<JSONObject>();
    private final VersionAdapter adapter = new VersionAdapter();
    private String query = "";
    private boolean showSnapshots;
    private boolean showOldBeta;
    private boolean showOldAlpha;

    public VersionPickerDialog(Activity activity, boolean vanilla, String current,
                               Listener listener) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.vanilla = vanilla;
        this.current = current;
        this.listener = listener;
        // Default: Release only (the desktop's default unless
        // show_snapshots_default is on).
        FolaApp app = FolaApp.get();
        this.showSnapshots = FolaApp.optBoolean(app.settings(), "advanced",
                "show_snapshots_default", false);
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
        load();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();

        LinearLayout root = Ui.column(activity, theme.background);
        int hpad = Ui.dp(activity, 16);

        // Top bar.
        LinearLayout bar = Ui.row(activity, 0);
        bar.setPadding(hpad, Ui.dp(activity, 12), hpad, Ui.dp(activity, 12));
        bar.addView(Ui.iconButton(activity, R.drawable.ic_arrow_back,
                theme.onSurfaceVariant, "Back", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                dismiss();
            }
        }), new LinearLayout.LayoutParams(Ui.dp(activity, 44), Ui.dp(activity, 44)));
        LinearLayout titles = Ui.column(activity, 0);
        titles.addView(Ui.text(activity, "Select game version", 20, theme.onBackground, true));
        titles.addView(Ui.text(activity, versions.size() + " versions",
                12, theme.onSurfaceVariant, false));
        LinearLayout.LayoutParams titleLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        titleLp.leftMargin = Ui.dp(activity, 8);
        bar.addView(titles, titleLp);
        root.addView(bar, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // Search + filters.
        search = new EditText(activity);
        search.setHint("Search versions...");
        Ui.size(search, 14);
        search.setTextColor(theme.onBackground);
        search.setHintTextColor(theme.onSurfaceFaint);
        search.setBackground(Ui.outlinedField(activity, theme.surface, theme.outlineVariant, 14));
        int spad = Ui.dp(activity, 12);
        search.setPadding(spad, 0, spad, 0);
        search.setSingleLine(true);
        LinearLayout.LayoutParams searchLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        searchLp.leftMargin = hpad;
        searchLp.rightMargin = hpad;
        root.addView(search, searchLp);
        search.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int a, int b, int c) {
            }

            @Override
            public void onTextChanged(CharSequence s, int a, int b, int c) {
            }

            @Override
            public void afterTextChanged(Editable s) {
                query = s.toString().trim().toLowerCase();
                applyFilters();
            }
        });

        if (vanilla) {
            filterRow = Ui.row(activity, 0);
            filterRow.setPadding(hpad, Ui.dp(activity, 8), hpad, Ui.dp(activity, 8));
            addFilter("Release", true);
            addFilter("Snapshots", showSnapshots);
            addFilter("Beta", showOldBeta);
            addFilter("Alpha", showOldAlpha);
            root.addView(Ui.chipsScroll(activity, filterRow), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        list = new ListView(activity);
        list.setDivider(null);
        list.setDividerHeight(Ui.dp(activity, 6));
        list.setAdapter(adapter);
        // The last rows clear the card's rounded bottom edge.
        list.setPadding(0, 0, 0, Ui.dp(activity, 16));
        list.setClipToPadding(false);
        root.addView(list, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        setContentView(root);
        // The fullscreen version picker keeps the desktop's cover-everything
        // size, but rides inside the shared M3 modal motion.
        Dialogs.frame(this, root, activity, 560);
        Window window = getWindow();
        if (window != null) {
            // As tall as the window the user can actually see — not the
            // display's pixel count, which runs under the system bars.
            int max = SafeInsets.visibleHeightPx(activity) - Ui.dp(activity, 48);
            android.view.WindowManager.LayoutParams lp = window.getAttributes();
            lp.height = Math.max(Ui.dp(activity, 240), max);
            window.setAttributes(lp);
        }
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

    private void addFilter(final String label, boolean startOn) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        final boolean[] on = {startOn};
        final TextView chip = Ui.pill(activity, label,
                on[0] ? theme.onPrimaryContainer : theme.onSurfaceVariant,
                on[0] ? theme.primaryContainer : theme.surfaceHighest);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.rightMargin = Ui.dp(activity, 8);
        filterRow.addView(chip, lp);
        chip.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                on[0] = !on[0];
                chip.setTextColor(on[0] ? theme.onPrimaryContainer : theme.onSurfaceVariant);
                chip.setBackground(Ui.rounded(activity,
                        on[0] ? theme.primaryContainer : theme.surfaceHighest, Ui.R_CHIP));
                if ("Release".equals(label)) {
                    // Release re-enables when all others are off (desktop rule).
                } else if ("Snapshots".equals(label)) {
                    showSnapshots = on[0];
                } else if ("Beta".equals(label)) {
                    showOldBeta = on[0];
                } else {
                    showOldAlpha = on[0];
                }
                applyFilters();
            }
        });
        // keep the initial states honest
        if ("Snapshots".equals(label)) {
            showSnapshots = startOn;
        } else if ("Beta".equals(label)) {
            showOldBeta = startOn;
        } else if ("Alpha".equals(label)) {
            showOldAlpha = startOn;
        }
    }

    private void load() {
        FolaApp.get().call(new FolaApp.LauncherCall<JSONArray>() {
            @Override
            public JSONArray run() throws Exception {
                String raw = Launcher.catalogVersions();
                JSONObject parsed = new JSONObject(raw);
                return parsed.optJSONArray("versions");
            }
        }, new FolaApp.Ui<JSONArray>() {
            @Override
            public void onUi(JSONArray result) {
                versions.clear();
                if (result != null) {
                    for (int i = 0; i < result.length(); i++) {
                        JSONObject version = result.optJSONObject(i);
                        if (version != null) {
                            versions.add(version);
                        }
                    }
                }
                applyFilters();
            }
        });
    }

    private void applyFilters() {
        shown.clear();
        for (JSONObject version : versions) {
            String id = version.optString("id", "").toLowerCase();
            String kind = version.optString("kind", "");
            if (query != null && !query.isEmpty() && !id.contains(query)) {
                continue;
            }
            boolean keep;
            if (!vanilla) {
                keep = "release".equalsIgnoreCase(kind);
            } else {
                boolean release = "release".equalsIgnoreCase(kind);
                boolean snapshot = "snapshot".equalsIgnoreCase(kind);
                boolean beta = "old_beta".equalsIgnoreCase(kind);
                boolean alpha = "old_alpha".equalsIgnoreCase(kind);
                keep = (release && !showSnapshots && !showOldBeta && !showOldAlpha)
                        || (release)
                        || (snapshot && showSnapshots)
                        || (beta && showOldBeta)
                        || (alpha && showOldAlpha);
            }
            if (keep) {
                shown.add(version);
            }
        }
        adapter.notifyDataSetChanged();
    }

    private String kindLabel(String kind) {
        if ("snapshot".equalsIgnoreCase(kind)) {
            return "Snapshot";
        }
        if ("old_beta".equalsIgnoreCase(kind)) {
            return "Old Beta";
        }
        if ("old_alpha".equalsIgnoreCase(kind)) {
            return "Old Alpha";
        }
        return "Release";
    }

    private final class VersionAdapter extends BaseAdapter {
        @Override
        public int getCount() {
            return shown.size();
        }

        @Override
        public Object getItem(int position) {
            return shown.get(position);
        }

        @Override
        public long getItemId(int position) {
            return position;
        }

        @Override
        public View getView(int position, View convertView, ViewGroup parent) {
            final JSONObject version = shown.get(position);
            final FolaTheme.Spec theme = FolaApp.get().theme();
            LinearLayout card = convertView instanceof LinearLayout
                    ? (LinearLayout) convertView : null;
            if (card == null) {
                card = Ui.row(activity, 0);
                card.setBackground(Ui.rounded(activity, theme.surface, 12));
                int pad = Ui.dp(activity, 12);
                card.setPadding(pad, pad, pad, pad);
            } else {
                card.removeAllViews();
            }
            LinearLayout texts = Ui.column(activity, 0);
            texts.addView(Ui.text(activity, version.optString("id", ""),
                    15, theme.onBackground, true));
            texts.addView(Ui.text(activity, kindLabel(version.optString("kind", "")),
                    11, theme.onSurfaceVariant, false));
            card.addView(texts, new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            if (version.optString("id", "").equals(current)) {
                android.widget.ImageView check = new android.widget.ImageView(activity);
                check.setImageResource(R.drawable.ic_check);
                check.setColorFilter(theme.primary);
                card.addView(check, new LinearLayout.LayoutParams(
                        Ui.dp(activity, 20), Ui.dp(activity, 20)));
            }
            card.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    listener.onVersionPicked(version.optString("id", ""));
                    dismiss();
                }
            });
            return card;
        }
    }
}
