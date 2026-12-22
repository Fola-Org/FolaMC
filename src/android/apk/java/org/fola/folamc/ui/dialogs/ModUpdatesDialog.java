package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.Ui;
import org.json.JSONArray;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;

/**
 * The "Mod updates" dialog — the Android body of the desktop's update
 * check: every installed mod with a recorded provider origin is
 * re-fetched and compared by label against the newest file the
 * instance can still run. Each row offers its Update; Update all
 * applies the pending ones. Answers land inline like every other
 * launcher dialog.
 */
public final class ModUpdatesDialog extends Dialog implements Dialogs.Now {

    /** Called after any update applied (the caller rescans its views). */
    public interface Done {
        void onDone();
    }

    private final Activity activity;
    private final String rel;
    private final Done done;

    private LinearLayout list;
    private TextView errorLine;
    private TextView updateAllButton;
    private LinearLayout busyLine;

    private final List<JSONObject> updates = new ArrayList<JSONObject>();
    private final List<String> updatedFiles = new ArrayList<String>();
    private String busyFile;

    public ModUpdatesDialog(Activity activity, String rel, Done done) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.rel = rel;
        this.done = done;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
        check();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout root = Ui.column(activity, theme.background);

        root.addView(Ui.text(activity, "Mod updates", 20, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        root.addView(Ui.text(activity,
                "The providers are asked for a newer file this instance can run.",
                13, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        list = Ui.column(activity, 0);
        LinearLayout.LayoutParams listLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(listLp, activity, 0, 14, 0, 0);
        root.addView(list, listLp);

        errorLine = Ui.text(activity, "", 12, theme.error, false);
        errorLine.setVisibility(View.GONE);
        root.addView(errorLine, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        busyLine = Ui.row(activity, 0);
        busyLine.addView(Ui.text(activity, "Checking the providers for newer files\u2026",
                13, theme.onSurfaceVariant, false), new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        busyLine.setVisibility(View.GONE);
        root.addView(busyLine, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout actions = Ui.row(activity, 0);
        LinearLayout.LayoutParams actionsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(actionsLp, activity, 0, 18, 0, 0);
        actions.setGravity(Gravity.RIGHT);
        TextView close = Dialogs.pill(activity, "Close",
                theme.surfaceHighest, theme.onSurfaceVariant, 20);
        close.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                Dialogs.close(ModUpdatesDialog.this);
            }
        });
        actions.addView(close, new LinearLayout.LayoutParams(
                Ui.dp(activity, 108), Ui.dp(activity, 46)));
        updateAllButton = Dialogs.pill(activity, "Update all",
                theme.primary, theme.onPrimary, 20);
        LinearLayout.LayoutParams allLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 132), Ui.dp(activity, 46));
        allLp.leftMargin = Ui.dp(activity, 10);
        actions.addView(updateAllButton, allLp);
        updateAllButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                for (JSONObject update : new ArrayList<JSONObject>(updates)) {
                    String filename = update.optString("filename", "");
                    if (!updatedFiles.contains(filename)) {
                        apply(filename);
                    }
                }
            }
        });
        root.addView(actions, actionsLp);

        ScrollView scroll = new ScrollView(activity);
        scroll.addView(root, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        setContentView(scroll);
        Dialogs.frame(this, root, activity, 480);
    }

    // ----------------------------------------------------------------
    // The check

    private void check() {
        busyLine.setVisibility(View.VISIBLE);
        FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
            @Override
            public JSONObject run() throws Exception {
                return new JSONObject(Launcher.modUpdatesCheck(rel));
            }
        }, new FolaApp.Ui<JSONObject>() {
            @Override
            public void onUi(JSONObject result) {
                busyLine.setVisibility(View.GONE);
                if (result == null || result.has("error")) {
                    errorLine.setText(result == null
                            ? "The update check failed."
                            : result.optString("error"));
                    errorLine.setVisibility(View.VISIBLE);
                    paintEmpty("Could not check the providers.");
                    return;
                }
                updates.clear();
                JSONArray listJson = result.optJSONArray("updates");
                if (listJson != null) {
                    for (int i = 0; i < listJson.length(); i++) {
                        JSONObject update = listJson.optJSONObject(i);
                        if (update != null) {
                            updates.add(update);
                        }
                    }
                }
                if (updates.isEmpty()) {
                    paintEmpty("Everything is up to date");
                } else {
                    paintList();
                }
                paintUpdateAll();
            }
        });
    }

    private void paintEmpty(String headline) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        list.removeAllViews();
        LinearLayout card = Ui.column(activity, 0);
        card.setBackground(Ui.rounded(activity, theme.surface, 16));
        int pad = Ui.dp(activity, 16);
        card.setPadding(pad, pad, pad, pad);
        card.addView(Ui.icon(activity, R.drawable.ic_check,
                theme.onSurfaceVariant, 20), new LinearLayout.LayoutParams(
                Ui.dp(activity, 20), Ui.dp(activity, 20)));
        card.addView(Ui.text(activity, headline, 14, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT));
        card.addView(Ui.text(activity,
                "No provider has a newer file for this instance's version and loader.",
                12, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));
        list.addView(card, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    private void paintList() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        list.removeAllViews();
        for (final JSONObject update : updates) {
            final String filename = update.optString("filename", "");
            String current = update.optString("current", "");
            JSONObject file = update.optJSONObject("file");
            String latest = file == null ? "" : file.optString("label", "");
            LinearLayout row = Ui.column(activity, 0);
            row.setBackground(Ui.rounded(activity, theme.surface, Ui.R_ROW));
            int pad = Ui.dp(activity, 12);
            row.setPadding(pad, pad, pad, pad);

            TextView name = Ui.text(activity, filename, 14, theme.onBackground, true);
            name.setMaxLines(1);
            name.setEllipsize(TextUtils.TruncateAt.MIDDLE);
            row.addView(name, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT));
            row.addView(Ui.text(activity,
                    current + "  \u2192  " + latest, 12,
                    theme.onSurfaceVariant, false), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT));

            boolean updated = updatedFiles.contains(filename);
            TextView apply = Dialogs.pill(activity, updated ? "Updated" : "Update",
                    updated ? theme.secondaryContainer : theme.primary,
                    updated ? theme.onSecondaryContainer : theme.onPrimary, 18);
            apply.setTextSize(13);
            LinearLayout.LayoutParams applyLp = new LinearLayout.LayoutParams(
                    Ui.dp(activity, 118), Ui.dp(activity, 42));
            applyLp.topMargin = Ui.dp(activity, 8);
            row.addView(apply, applyLp);
            apply.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    apply(filename);
                }
            });
            list.addView(row, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT));
            LinearLayout.LayoutParams gap = Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 8));
            list.addView(new View(activity), gap);
        }
        // The last gap is layout glue, not a row.
        if (list.getChildCount() > 0) {
            list.removeViewAt(list.getChildCount() - 1);
        }
        paintUpdateAll();
    }

    private void paintUpdateAll() {
        boolean anyPending = false;
        for (JSONObject update : updates) {
            if (!updatedFiles.contains(update.optString("filename", ""))) {
                anyPending = true;
                break;
            }
        }
        updateAllButton.setVisibility(anyPending ? View.VISIBLE : View.GONE);
    }

    // ----------------------------------------------------------------
    // Applying

    private void apply(final String filename) {
        if (busyFile != null) {
            return; // one update at a time, like the desktop's busy_file
        }
        busyFile = filename;
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.modUpdateApply(rel, filename);
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                busyFile = null;
                try {
                    JSONObject parsed = raw == null
                            ? new JSONObject() : new JSONObject(raw);
                    if (parsed.optBoolean("ok")) {
                        updatedFiles.add(filename);
                        paintList();
                        if (done != null) {
                            done.onDone();
                        }
                    } else {
                        errorLine.setText(parsed.optString("error",
                                "Could not update " + filename + "."));
                        errorLine.setVisibility(View.VISIBLE);
                    }
                } catch (Exception e) {
                    errorLine.setText("Could not update " + filename + ".");
                    errorLine.setVisibility(View.VISIBLE);
                }
            }
        });
    }

    @Override
    public void dismissNow() {
        super.dismiss();
    }
}
