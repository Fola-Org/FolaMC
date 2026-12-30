package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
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
 * The "Export Instance" dialog — the Android body of the desktop's
 * ExportDialog: pick one of the four formats (MRPACK / FMCPACK / ZIP /
 * FMCZIP), tick the content sections (Mods, Config, Resource packs,
 * Shader packs, Worlds, Screenshots), then export. The archive is
 * written through the shared export_modpack_blocking into the app
 * cache and handed to the system save picker (SAF), so the user picks
 * where it lands.
 */
public final class ExportDialog extends Dialog implements Dialogs.Now {

    /** Called with the staged archive path when the export is ready for
     * the save picker (the activity owns the SAF flow). */
    public interface Ready {
        void onReady(String stagedPath, String fileName, String mime);
    }

    private static final String[] FORMATS = {"MRPACK", "FMCPACK", "ZIP", "FMCZIP"};
    private static final String[] EXTENSIONS = {"mrpack", "fmcpack", "zip", "fmczip"};
    private static final String[] SECTIONS = {
            "Mods", "Config", "Resource packs", "Shader packs", "Worlds", "Screenshots",
    };

    private final Activity activity;
    private final String rel;
    private final String instanceName;
    private final Ready ready;

    private int format = 3;          // ZIP (the desktop default)
    private final boolean[] picked = {true, true, true, false, false, false};

    private TextView errorLine;
    private TextView exportButton;
    private LinearLayout busyLine;
    /** Set while a warning is on screen: saves the already packed file. */
    private Runnable pendingSave;

    public ExportDialog(Activity activity, String rel, String instanceName, Ready ready) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.rel = rel;
        this.instanceName = instanceName == null || instanceName.isEmpty()
                ? rel.substring(rel.lastIndexOf('/') + 1) : instanceName;
        this.ready = ready;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout root = Ui.column(activity, theme.background);

        TextView title = Ui.text(activity, "Export " + instanceName, 20,
                theme.onBackground, true);
        // An instance name can be long: two lines, then an ellipsis.
        Ui.lines(title, 2);
        root.addView(title, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        root.addView(Ui.text(activity,
                "Pack the picked content into a file you can share or re-import.",
                13, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // ── the format row ──────────────────────────────────────────────
        LinearLayout formatRow = Ui.row(activity, 0);
        LinearLayout.LayoutParams formatLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(formatLp, activity, 0, 14, 0, 0);
        root.addView(Ui.chipsScroll(activity, formatRow), formatLp);
        for (int i = 0; i < FORMATS.length; i++) {
            final int index = i;
            TextView chip = Ui.pill(activity, FORMATS[i],
                    i == format ? theme.onPrimaryContainer : theme.onSurfaceVariant,
                    i == format ? theme.primaryContainer : theme.surfaceHighest);
            chip.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    if (isPacking()) {
                        return;
                    }
                    format = index;
                    clearPendingSave();
                    paintFormats(formatRow);
                }
            });
            LinearLayout.LayoutParams chipLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            if (i > 0) {
                chipLp.leftMargin = Ui.dp(activity, 8);
            }
            formatRow.addView(chip, chipLp);
        }

        // ── the sections ───────────────────────────────────────────────
        root.addView(Ui.text(activity, "Content", 13, theme.onBackground, true), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        LinearLayout sectionCard = Ui.column(activity, 0);
        sectionCard.setBackground(Ui.rounded(activity, theme.surface, 16));
        int pad = Ui.dp(activity, 6);
        sectionCard.setPadding(pad, pad, pad, pad);
        LinearLayout.LayoutParams cardLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(cardLp, activity, 0, 8, 0, 0);
        root.addView(sectionCard, cardLp);
        for (int i = 0; i < SECTIONS.length; i++) {
            final int index = i;
            LinearLayout row = Ui.row(activity, 0);
            row.setPadding(Ui.dp(activity, 10), Ui.dp(activity, 10),
                    Ui.dp(activity, 10), Ui.dp(activity, 10));
            row.setBackground(Ui.ripple(activity, theme.surface, Ui.R_ROW));
            TextView box = Ui.text(activity, picked[i] ? "\u2713" : "", 14,
                    theme.primary, true);
            box.setBackground(Ui.rounded(activity,
                    picked[i] ? theme.primaryContainer : theme.surfaceHighest, 8));
            box.setGravity(Gravity.CENTER);
            row.addView(box, new LinearLayout.LayoutParams(
                    Ui.dp(activity, 26), Ui.dp(activity, 26)));
            LinearLayout.LayoutParams textLp = new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            textLp.leftMargin = Ui.dp(activity, 12);
            row.addView(Ui.text(activity, SECTIONS[i], 14,
                    theme.onBackground, false), textLp);
            final View[] rowRef = new View[]{row, box};
            row.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    if (isPacking()) {
                        return;
                    }
                    picked[index] = !picked[index];
                    clearPendingSave();
                    ((TextView) rowRef[1]).setText(picked[index] ? "\u2713" : "");
                    rowRef[1].setBackground(Ui.rounded(activity,
                            picked[index] ? theme.primaryContainer : theme.surfaceHighest, 8));
                }
            });
            sectionCard.addView(row, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        // ── status + actions ─────────────────────────────────────────────
        errorLine = Ui.text(activity, "", 12, theme.error, false);
        errorLine.setVisibility(View.GONE);
        root.addView(errorLine, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        busyLine = Ui.row(activity, 0);
        busyLine.addView(Ui.text(activity, "Packing\u2026", 13,
                theme.onSurfaceVariant, false), new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        busyLine.setVisibility(View.GONE);
        root.addView(busyLine, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout actions = Ui.row(activity, 0);
        LinearLayout.LayoutParams actionsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(actionsLp, activity, 0, 18, 0, 0);
        actions.setGravity(Gravity.RIGHT);
        TextView cancel = Dialogs.pill(activity, "Cancel",
                theme.surfaceHighest, theme.onSurfaceVariant, 20);
        cancel.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                Dialogs.close(ExportDialog.this);
            }
        });
        actions.addView(cancel, new LinearLayout.LayoutParams(
                0, Ui.dp(activity, 46), 1f));
        exportButton = Dialogs.pill(activity, "Export",
                theme.primary, theme.onPrimary, 20);
        LinearLayout.LayoutParams exportLp = new LinearLayout.LayoutParams(
                0, Ui.dp(activity, 46), 1f);
        exportLp.leftMargin = Ui.dp(activity, 10);
        actions.addView(exportButton, exportLp);
        exportButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (pendingSave != null) {
                    pendingSave.run();
                } else {
                    export();
                }
            }
        });
        root.addView(actions, actionsLp);

        setContentView(Dialogs.card(activity, root));
        Dialogs.frame(this, root, activity, 420);
    }

    private void paintFormats(LinearLayout formatRow) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        for (int i = 0; i < formatRow.getChildCount(); i++) {
            View child = formatRow.getChildAt(i);
            if (child instanceof TextView) {
                TextView chip = (TextView) child;
                boolean active = FORMATS[format].equals(chip.getText().toString());
                chip.setTextColor(active
                        ? theme.onPrimaryContainer : theme.onSurfaceVariant);
                chip.setBackground(Ui.rounded(activity,
                        active ? theme.primaryContainer : theme.surfaceHighest, Ui.R_CHIP));
            }
        }
    }

    private boolean isPacking() {
        return busyLine.getVisibility() == View.VISIBLE;
    }

    private void clearPendingSave() {
        if (pendingSave != null) {
            pendingSave = null;
            errorLine.setVisibility(View.GONE);
            exportButton.setText("Export");
        }
    }

    private void export() {
        if (isPacking()) {
            return;
        }
        errorLine.setVisibility(View.GONE);
        JSONArray sections = new JSONArray();
        for (int i = 0; i < SECTIONS.length; i++) {
            if (picked[i]) {
                sections.put(SECTIONS[i]);
            }
        }
        if (sections.length() == 0) {
            errorLine.setText("Pick at least one content section.");
            errorLine.setVisibility(View.VISIBLE);
            return;
        }
        // Stage into the app cache; the save picker then streams it out.
        final java.io.File staged = new java.io.File(
                new java.io.File(activity.getCacheDir(), "export"),
                instanceName.replaceAll("[^A-Za-z0-9._-]", "-")
                        + "." + EXTENSIONS[format]);
        staged.getParentFile().mkdirs();
        busyLine.setVisibility(View.VISIBLE);
        final String formatLabel = FORMATS[format];
        final String sectionsJson = sections.toString();
        final String dest = staged.getAbsolutePath();
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.instanceExport(rel, formatLabel, sectionsJson, dest);
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                busyLine.setVisibility(View.GONE);
                try {
                    JSONObject parsed = raw == null
                            ? new JSONObject() : new JSONObject(raw);
                    if (parsed.optBoolean("ok")) {
                        Runnable save = new Runnable() {
                            @Override
                            public void run() {
                                Dialogs.close(ExportDialog.this);
                                if (ready != null) {
                                    ready.onReady(staged.getAbsolutePath(),
                                            staged.getName(), "application/zip");
                                }
                            }
                        };
                        if (parsed.isNull("warning")) {
                            save.run();
                        } else {
                            pendingSave = save;
                            errorLine.setText(parsed.optString("warning"));
                            errorLine.setVisibility(View.VISIBLE);
                            exportButton.setText("Save");
                        }
                    } else {
                        errorLine.setText(parsed.optString("error",
                                "The export failed."));
                        errorLine.setVisibility(View.VISIBLE);
                    }
                } catch (Exception e) {
                    errorLine.setText("The export failed.");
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
