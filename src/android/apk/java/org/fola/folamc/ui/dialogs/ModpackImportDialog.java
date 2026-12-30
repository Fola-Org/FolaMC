package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.MainView;
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.Ui;
import org.json.JSONObject;

/**
 * The modpack import dialog — the desktop's "Upload a modpack" flow:
 * the picked archive's inspect report (format, name, game version,
 * loader, content counts) with the Install action, which routes through
 * the destination dialog (§3.1, the group) before creating the instance
 * and running the install job on the bridge.
 */
public final class ModpackImportDialog extends Dialog implements Dialogs.Now {

    private final Activity activity;
    private final MainView shell;
    private final JSONObject info;
    private TextView statusLine;
    private boolean installing;

    public ModpackImportDialog(Activity activity, MainView shell, JSONObject info) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.shell = shell;
        this.info = info;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();

        LinearLayout card = Ui.column(activity, 0);

        // header: the pack icon tile + name + format pill
        LinearLayout header = Ui.row(activity, 0);
        ImageView icon = new ImageView(activity);
        icon.setImageResource(R.drawable.ic_inventory_2);
        icon.setColorFilter(theme.primary);
        LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 40), Ui.dp(activity, 40));
        iconLp.rightMargin = Ui.dp(activity, 12);
        header.addView(icon, iconLp);

        LinearLayout titleBlock = Ui.column(activity, 0);
        String name = info.optString("name", "Modpack");
        TextView title = Ui.text(activity, name, 18, theme.onBackground, true);
        titleBlock.addView(title);
        TextView format = Ui.pill(activity,
                info.optString("format", "ZIP") + (info.optBoolean("bundles_jars")
                        ? " \u00b7 jars inside" : " \u00b7 manifest"),
                theme.onSecondaryContainer, theme.secondaryContainer);
        LinearLayout.LayoutParams formatLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        formatLp.topMargin = Ui.dp(activity, 4);
        titleBlock.addView(format, formatLp);
        header.addView(titleBlock, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        card.addView(header);

        // rows: version / loader / content
        addRow(card, "Minecraft", info.optString("game_version", "\u2014"));
        String loader = info.optString("loader", "Vanilla");
        String loaderVersion = info.optString("loader_version", "");
        if (loaderVersion == null || loaderVersion.isEmpty()
                || "Stable".equals(loaderVersion) || "Latest".equals(loaderVersion)) {
            loaderVersion = "";
        }
        addRow(card, "Loader",
                loader + (loaderVersion.isEmpty() ? "" : " " + loaderVersion));
        int entries = info.optInt("entries", 0);
        int downloads = info.optInt("downloads", 0);
        addRow(card, "Content", entries + " files in the pack"
                + (downloads > 0 ? ", " + downloads + " downloads" : ""));

        statusLine = Ui.text(activity, "", 13, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams statusLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        statusLp.topMargin = Ui.dp(activity, 8);
        card.addView(statusLine, statusLp);

        // actions: Install (→ destination) + Cancel
        TextView install = Dialogs.pill(activity, "Install",
                theme.primary, theme.onPrimary, Ui.R_ROW);
        LinearLayout.LayoutParams installLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52));
        installLp.topMargin = Ui.dp(activity, 20);
        card.addView(install, installLp);
        install.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (!installing) {
                    chooseDestination();
                }
            }
        });

        TextView cancel = Dialogs.pill(activity, "Cancel",
                0, theme.primary, 0);
        cancel.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                Dialogs.close(ModpackImportDialog.this);
            }
        });
        LinearLayout.LayoutParams cancelLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        cancelLp.topMargin = Ui.dp(activity, 8);
        card.addView(cancel, cancelLp);

        setContentView(Dialogs.card(activity, card));
        Dialogs.frame(this, card, activity, 420);
    }

    private void addRow(LinearLayout card, String label, String value) {
        FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout row = Ui.row(activity, theme.surface);
        row.setBackground(Ui.rounded(activity, theme.surface, Ui.R_ROW));
        int pad = Ui.dp(activity, 12);
        row.setPadding(pad, pad, pad, pad);
        TextView key = Ui.text(activity, label, 13, theme.onSurfaceVariant, false);
        Ui.ellipsis(key);
        row.addView(key, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        TextView val = Ui.text(activity, value, 13, theme.onBackground, true);
        // The value takes the rest of the row and clips at its end.
        Ui.ellipsis(val);
        LinearLayout.LayoutParams valLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        valLp.leftMargin = Ui.dp(activity, 12);
        row.addView(val, valLp);
        LinearLayout.LayoutParams rowLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        rowLp.topMargin = Ui.dp(activity, 10);
        card.addView(row, rowLp);
    }

    /**
     * §3.1 exactly like the custom-create flow: the destination (an
     * existing group, a new group, or No group) is chosen before the
     * instance is created, then the install job runs.
     */
    private void chooseDestination() {
        new DestinationDialog(activity, new DestinationDialog.Picked() {
            @Override
            public void onPicked(final String group) {
                startInstall(group);
            }
        }).show();
    }

    private void startInstall(final String group) {
        if (installing) {
            return;
        }
        installing = true;
        statusLine.setText("Creating the instance\u2026");
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                JSONObject cfg = new JSONObject();
                cfg.put("name", info.optString("name", "Modpack"));
                cfg.put("engine", "java");
                cfg.put("loader", info.optString("loader", "Vanilla"));
                cfg.put("game_version", info.optString("game_version", "26.4"));
                String loaderVersion = info.optString("loader_version", "");
                if (loaderVersion == null || loaderVersion.isEmpty()) {
                    loaderVersion = "Latest";
                }
                cfg.put("loader_version", loaderVersion);
                return Launcher.modpackInstallStart(cfg.toString(),
                        group == null ? "null" : JSONObject.quote(group),
                        info.optString("path", ""));
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                installing = false;
                JSONObject parsed = parse(raw);
                if (!parsed.optBoolean("ok")) {
                    statusLine.setText(parsed.optString("error",
                            "Could not create the instance."));
                    return;
                }
                Dialogs.close(ModpackImportDialog.this);
                new ModpackInstallDialog(activity, shell, parsed.optString("rel", ""),
                        info).show();
            }
        });
    }

    /** Null-safe {"error": ...} parse for the UI callbacks. */
    private static JSONObject parse(String raw) {
        try {
            return new JSONObject(raw);
        } catch (Exception e) {
            return new JSONObject();
        }
    }

    @Override
    public void dismissNow() {
        super.dismiss();
    }
}
