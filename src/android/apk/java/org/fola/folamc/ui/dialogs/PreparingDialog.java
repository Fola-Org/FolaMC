package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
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
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.Ui;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * The "Preparing …" dialog (the desktop's preparing state machine):
 * one row per step with the M3E circular/linear progress, the error state
 * with Retry, and the auto-advance into the java picker on success —
 * driven by polling {@link Launcher#prepareStatus()} while an OS thread
 * runs the pipeline in the mobile-java crate.
 */
public final class PreparingDialog extends Dialog implements Dialogs.Now {

    /** Success hand-off: the picker follows the dialog (desktop order). */
    public interface Done {
        void onPrepared(String rel, String gameVersion);
    }

    private static final long POLL_MS = 200;

    private final Activity activity;
    private final String rel;
    private final String loader;
    private final String loaderVersion;
    private final String gameVersion;
    private final Done done;

    private final Handler ui = new Handler(Looper.getMainLooper());
    private LinearLayout stepsList;
    private TextView statusLine;
    private LinearLayout actions;
    private boolean retrying;
    private boolean finished;

    public PreparingDialog(Activity activity, String rel, String loader,
                           String loaderVersion, String gameVersion, Done done) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.rel = rel;
        this.loader = loader;
        this.loaderVersion = loaderVersion;
        this.gameVersion = gameVersion;
        this.done = done;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
        start();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout root = Ui.column(activity, theme.background);

        TextView title = Ui.text(activity, title(), 20, theme.onBackground, true);
        root.addView(title, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        statusLine = Ui.text(activity, "Starting…", 13, theme.onSurfaceVariant, false);
        statusLine.setLineSpacing(Ui.dp(activity, 2), 1f);
        root.addView(statusLine, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        stepsList = Ui.column(activity, 0);
        LinearLayout.LayoutParams listLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(listLp, activity, 0, 14, 0, 0);
        root.addView(stepsList, listLp);

        actions = Ui.row(activity);
        LinearLayout.LayoutParams actionsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(actionsLp, activity, 0, 14, 0, 0);
        actions.setVisibility(View.GONE);
        root.addView(actions, actionsLp);

        setContentView(root);
        Dialogs.frame(this, root, activity, 480);
        // Poll as soon as the window is attached (the harness flushes posts).
        root.post(new Runnable() {
            @Override
            public void run() {
                pollLoop.run();
            }
        });
    }

    private String title() {
        return "Vanilla".equals(loader)
                ? "Preparing Minecraft" : "Preparing " + loader;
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

    /** Kick the pipeline off through the bridge. */
    private void start() {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.instancePrepareStart(rel, loader, loaderVersion, gameVersion);
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                // The poll loop (started in onStart) drives the dialog now.
            }
        });
    }

    /** Poll prepareStatus until the flow is done or failed. */
    private final Runnable pollLoop = new Runnable() {
        @Override
        public void run() {
            if (finished) {
                return;
            }
            if (Motion.seen) {
                // The harness renders one settled frame — fetch + paint
                // once; a live poll loop would re-post forever under the
                // Handler shim's flush.
                paintOnce();
                return;
            }
            FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                @Override
                public String run() throws Exception {
                    return Launcher.prepareStatus();
                }
            }, new FolaApp.Ui<String>() {
                @Override
                public void onUi(String raw) {
                    if (finished) {
                        return;
                    }
                    try {
                        JSONObject status = raw == null
                                ? new JSONObject() : new JSONObject(raw);
                        boolean matches = rel.equals(status.optString("rel", ""))
                                && titleFlow().equals(status.optString("flow", ""));
                        if (matches && !status.optBoolean("done", false)) {
                            paint(status);
                            ui.postDelayed(pollLoop, POLL_MS);
                            return;
                        }
                        if (matches && status.optBoolean("done") && !retrying) {
                            String error = status.optString("error", "");
                            if (!error.isEmpty()) {
                                paintFailure(error);
                                return;
                            }
                            finished = true;
                            dismissNow();
                            if (done != null) {
                                done.onPrepared(rel, gameVersion);
                            }
                            return;
                        }
                        // The pipeline for another instance (or nothing yet):
                        // keep waiting — the seeded flow still owns this dialog.
                        ui.postDelayed(pollLoop, POLL_MS);
                    } catch (Exception e) {
                        ui.postDelayed(pollLoop, POLL_MS);
                    }
                }
            });
        }
    };

    /** One status fetch + paint, no reschedule (the harness path). */
    private void paintOnce() {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.prepareStatus();
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                try {
                    JSONObject status = raw == null
                            ? new JSONObject() : new JSONObject(raw);
                    if (rel.equals(status.optString("rel", ""))
                            && titleFlow().equals(status.optString("flow", ""))) {
                        paint(status);
                    }
                } catch (Exception ignored) {
                    // a malformed status leaves the dialog on its seed state
                }
            }
        });
    }

    private String titleFlow() {
        return "Vanilla".equals(loader) ? "vanilla" : loader;
    }

    /** Render the steps + the running step's progress (desktop sync_steps). */
    private void paint(JSONObject status) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        JSONArray steps = status.optJSONArray("steps");
        if (steps == null) {
            return;
        }
        statusLine.setText(status.optBoolean("running", false)
                ? "Working — you can keep this open or come back later."
                : "Almost done…");
        stepsList.removeAllViews();
        for (int i = 0; i < steps.length(); i++) {
            JSONObject step = steps.optJSONObject(i);
            if (step == null) {
                continue;
            }
            stepsList.addView(stepRow(theme, step));
        }
    }

    private LinearLayout stepRow(FolaTheme.Spec theme, JSONObject step) {
        LinearLayout row = Ui.row(activity);
        int pad = Ui.dp(activity, 6);
        row.setPadding(pad, pad, pad, pad);

        String state = step.optString("state", "pending");
        int icon = "done".equals(state) ? R.drawable.ic_check
                : "failed".equals(state) ? R.drawable.ic_error
                : R.drawable.ic_progress_activity;
        ImageView glyph = new ImageView(activity);
        glyph.setImageResource(icon);
        glyph.setColorFilter("done".equals(state) ? theme.primary
                : "failed".equals(state) ? theme.error
                : theme.onSurfaceVariant);
        row.addView(glyph, new LinearLayout.LayoutParams(
                Ui.dp(activity, 18), Ui.dp(activity, 18)));
        if ("running".equals(state) && !Motion.seen) {
            glyph.animate().rotation(360).setDuration(1200)
                    .setInterpolator(Motion.EXPRESSIVE_SPATIAL)
                    .withEndAction(spin(glyph)).start();
        }

        TextView label = Ui.text(activity, step.optString("label", ""), 14,
                theme.onBackground, "done".equals(state));
        label.setSingleLine(true);
        label.setEllipsize(android.text.TextUtils.TruncateAt.END);
        LinearLayout.LayoutParams labelLp = new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        labelLp.leftMargin = Ui.dp(activity, 10);
        row.addView(label, labelLp);

        float fraction = (float) step.optDouble("fraction", 0.0);
        if ("running".equals(state) && fraction > 0.0f) {
            View bar = new View(activity);
            bar.setBackground(Ui.rounded(activity, theme.primary, 2));
            LinearLayout.LayoutParams barLp = new LinearLayout.LayoutParams(
                    Ui.dp(activity, (int) (90 * fraction)), Ui.dp(activity, 4));
            barLp.gravity = Gravity.CENTER_VERTICAL;
            row.addView(bar, barLp);
            View track = new View(activity);
            track.setBackground(Ui.rounded(activity, theme.surfaceHighest, 2));
            LinearLayout.LayoutParams trackLp = new LinearLayout.LayoutParams(
                    Ui.dp(activity, (int) (90 * (1f - fraction))), Ui.dp(activity, 4));
            trackLp.gravity = Gravity.CENTER_VERTICAL;
            row.addView(track, trackLp);
        } else if ("running".equals(state) && !Motion.seen) {
            // Indeterminate: a thin moving dash (the M3E track). The
            // harness renders settled frames — no live animation there.
            View bar = new View(activity);
            bar.setBackground(Ui.rounded(activity, theme.primary, 2));
            LinearLayout.LayoutParams barLp = new LinearLayout.LayoutParams(
                    Ui.dp(activity, 28), Ui.dp(activity, 4));
            barLp.gravity = Gravity.CENTER_VERTICAL;
            bar.setTranslationX(-Ui.dp(activity, 28));
            bar.animate().translationX(Ui.dp(activity, 62)).setDuration(900)
                    .setInterpolator(Motion.EXPRESSIVE_EFFECTS)
                    .withEndAction(slide(bar)).start();
            row.addView(bar, barLp);
        }
        return row;
    }

    private Runnable spin(final ImageView glyph) {
        return new Runnable() {
            @Override
            public void run() {
                glyph.setRotation(0f);
                glyph.animate().rotation(360).setDuration(1200)
                        .setInterpolator(Motion.EXPRESSIVE_SPATIAL)
                        .withEndAction(spin(glyph)).start();
            }
        };
    }

    private Runnable slide(final View bar) {
        return new Runnable() {
            @Override
            public void run() {
                bar.setTranslationX(-Ui.dp(activity, 28));
                bar.animate().translationX(Ui.dp(activity, 62)).setDuration(900)
                        .setInterpolator(Motion.EXPRESSIVE_EFFECTS)
                        .withEndAction(slide(bar)).start();
            }
        };
    }

    /** The error state: message + Retry + Close (desktop fail + retry). */
    private void paintFailure(String message) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        statusLine.setText(message);
        statusLine.setTextColor(theme.error);
        actions.setVisibility(View.VISIBLE);
        actions.removeAllViews();

        TextView retry = Dialogs.pill(activity, "Retry",
                theme.primaryContainer, theme.onPrimaryContainer, Ui.R_ROW, 44);
        actions.addView(retry, new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        retry.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                retrying = false;
                statusLine.setTextColor(theme.onSurfaceVariant);
                actions.setVisibility(View.GONE);
                actions.removeAllViews();
                start();
                ui.postDelayed(pollLoop, POLL_MS);
            }
        });

        TextView close = Dialogs.pill(activity, "Close",
                theme.surfaceHigh, theme.onBackground, Ui.R_ROW, 44);
        LinearLayout.LayoutParams closeLp = new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        closeLp.leftMargin = Ui.dp(activity, 10);
        actions.addView(close, closeLp);
        close.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                finished = true;
                dismissNow();
            }
        });
        retrying = true;
    }
}
