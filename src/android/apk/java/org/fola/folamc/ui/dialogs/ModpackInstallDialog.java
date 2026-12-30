package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.os.Handler;
import android.os.Looper;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.MainView;
import org.fola.folamc.ui.Ui;
import org.json.JSONObject;

/**
 * The modpack install dialog — the desktop's `ModpackJob` card: the
 * stage line ("Reading the pack…" → "Extracting the pack…") with a
 * determinate bar over the manifest download counters, then the install
 * report (extracted / downloaded / skipped) or the error. On success it
 * hands over to the preparing flow exactly like the desktop's
 * start_vanilla_prepare / start_modded_prepare hand-off.
 */
public final class ModpackInstallDialog extends Dialog implements Dialogs.Now {

    private static final long POLL_MS = 300;

    private final Activity activity;
    private final MainView shell;
    private final String rel;
    private final JSONObject info;
    private final Handler main = new Handler(Looper.getMainLooper());

    private TextView stageLine;
    private TextView countLine;
    private TextView reportLine;
    private ProgressBar bar;
    private boolean finished;

    private final Runnable pollTick = new Runnable() {
        @Override
        public void run() {
            pollOnce();
        }
    };

    public ModpackInstallDialog(Activity activity, MainView shell, String rel,
                                 JSONObject info) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.shell = shell;
        this.rel = rel;
        this.info = info;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
        pollOnce();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();

        LinearLayout card = Ui.column(activity, 0);

        TextView title = Ui.text(activity,
                "Installing " + info.optString("name", "the pack"),
                20, theme.onBackground, true);
        // A pack name can be long: two lines, then an ellipsis.
        Ui.lines(title, 2);
        card.addView(title, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        stageLine = Ui.text(activity, "Reading the pack\u2026",
                14, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams stageLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(stageLp, activity, 0, 8, 0, 0);
        card.addView(stageLine, stageLp);

        bar = new ProgressBar(activity, null, android.R.attr.progressBarStyleHorizontal);
        bar.setProgressTintList(android.content.res.ColorStateList.valueOf(theme.primary));
        LinearLayout.LayoutParams barLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 8));
        Ui.margins(barLp, activity, 0, 12, 0, 0);
        card.addView(bar, barLp);

        countLine = Ui.text(activity, "", 12, theme.onSurfaceVariant, false);
        card.addView(countLine, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        reportLine = Ui.text(activity, "", 13, theme.onBackground, false);
        reportLine.setVisibility(View.GONE);
        LinearLayout.LayoutParams reportLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(reportLp, activity, 0, 10, 0, 0);
        card.addView(reportLine, reportLp);

        TextView done = Dialogs.pill(activity, "Continue",
                theme.primary, theme.onPrimary, Ui.R_ROW);
        done.setVisibility(View.GONE);
        done.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (!finished) {
                    return;
                }
                Dialogs.close(ModpackInstallDialog.this);
            }
        });
        LinearLayout.LayoutParams doneLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52));
        Ui.margins(doneLp, activity, 0, 16, 0, 0);
        card.addView(done, doneLp);
        doneButton = done;

        setContentView(Dialogs.card(activity, card));
        Dialogs.frame(this, card, activity, 420);
    }

    private TextView doneButton;

    private void pollOnce() {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() {
                return Launcher.modpackInstallStatus();
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                render(raw);
            }
        });
    }

    private void render(String raw) {
        if (finished) {
            return;
        }
        JSONObject status = parse(raw);
        statusSnapshot = status;
        FolaTheme.Spec theme = FolaApp.get().theme();

        String stage = status.optString("stage", "");
        if (!stage.isEmpty()) {
            stageLine.setText(stage);
        }
        long done = (long) (status.optDouble("done", 0) * 1000) / 1000;
        long total = (long) (status.optDouble("total", 0) * 1000) / 1000;
        int fraction = (int) Math.round(status.optDouble("fraction", 0) * 100);
        if (status.optBoolean("running")) {
            bar.setIndeterminate(false);
            bar.setProgress(Math.max(0, Math.min(100, fraction)));
            if (total > 0) {
                countLine.setText(done + " / " + total + " downloads");
            } else {
                countLine.setText("");
            }
            main.postDelayed(pollTick, POLL_MS);
            return;
        }

        // The job ended: report or error, then the prepare hand-off.
        finished = true;
        String error = status.optString("error", "");
        if (!error.isEmpty() && !"null".equals(error)) {
            stageLine.setText("The install failed");
            stageLine.setTextColor(theme.error);
            countLine.setText("");
            reportLine.setVisibility(View.VISIBLE);
            reportLine.setTextColor(theme.error);
            reportLine.setText(error);
        } else {
            JSONObject report = status.optJSONObject("report");
            bar.setProgress(100);
            countLine.setText("");
            reportLine.setVisibility(View.VISIBLE);
            if (report != null) {
                String text = report.optInt("extracted", 0) + " files extracted, "
                        + report.optInt("downloaded", 0) + " downloaded";
                int skipped = report.optInt("skipped_no_url", 0);
                if (skipped > 0) {
                    text += ", " + skipped + " without a URL (drop those in manually)";
                }
                reportLine.setText(text);
            }
        }
        doneButton.setVisibility(View.VISIBLE);
        if (shell != null) {
            shell.refreshInstances();
            handOverToPrepare();
        }
    }

    /**
     * The desktop's post-install hand-off: the pack only carried mods and
     * configs — the game parts (client jar / index / loader) still need
     * preparing, through the same preparing dialog the custom-create
     * flow uses.
     */
    private void handOverToPrepare() {
        JSONObject cfg = new JSONObject();
        try {
            cfg.put("loader", statusSnapshot.optString("loader",
                    info.optString("loader", "Vanilla")));
            cfg.put("loader_version", statusSnapshot.optString("loader_version",
                    info.optString("loader_version", "Latest")));
            cfg.put("game_version", statusSnapshot.optString("game_version",
                    info.optString("game_version", "")));
        } catch (Exception ignored) {
            // prepareInstance reads its own defaults
        }
        final JSONObject prepareCfg = cfg;
        doneButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                Dialogs.close(ModpackInstallDialog.this);
                shell.prepareInstance(rel, prepareCfg);
            }
        });
    }

    private JSONObject statusSnapshot;

    private JSONObject parse(String raw) {
        try {
            return new JSONObject(raw);
        } catch (Exception e) {
            return new JSONObject();
        }
    }

    @Override
    public void dismissNow() {
        main.removeCallbacks(pollTick);
        finished = true;
        super.dismiss();
    }

    @Override
    public void onBackPressed() {
        if (!finished) {
            // the install keeps running; the dialog stays to report it
            return;
        }
        super.onBackPressed();
    }
}
