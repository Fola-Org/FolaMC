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
import android.widget.ScrollView;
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
 * The "Do you want to install java" picker (the desktop's java picker):
 * one card per offer with its version and size, an install progress per
 * card while {@link Launcher#javaInstallStart(String, String)} runs on a
 * worker thread, and
 * a Skip that leaves the instance on the detected runtime (the desktop's
 * "Java can be installed later from Settings ▸ Java install").
 *
 * Two modes: instance-bound ({@code rel} set — one recommended offer per
 * provider, and a successful install records {@code java_path} on the
 * instance) and standalone (Settings ▸ Java installation's "Install
 * Java…" — every offer).
 */
public final class JavaPickerDialog extends Dialog implements Dialogs.Now {

    private static final long POLL_MS = 200;

    private final Activity activity;
    private final String rel;            // null = standalone (Settings)
    private final String gameVersion;
    private final Runnable onClosed;

    private final Handler ui = new Handler(Looper.getMainLooper());
    private LinearLayout providers;
    private TextView subtitle;
    private JSONObject sources;          // javaSourcesGet/Refresh payload
    private boolean finished;
    /** False until an install runs: an older install's result is not ours. */
    private boolean installSeen;

    public JavaPickerDialog(Activity activity, String rel, String gameVersion,
                            Runnable onClosed) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.rel = rel;
        this.gameVersion = gameVersion;
        this.onClosed = onClosed;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
        loadSources(false);
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout root = Ui.column(activity, theme.background);

        root.addView(Ui.text(activity, "Do you want to install java?",
                20, theme.onBackground, true), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        subtitle = Ui.text(activity, "Loading the providers…", 13,
                theme.onSurfaceVariant, false);
        subtitle.setLineSpacing(Ui.dp(activity, 2), 1f);
        root.addView(subtitle, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        providers = Ui.column(activity, 0);
        LinearLayout.LayoutParams listLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(listLp, activity, 0, 14, 0, 0);
        root.addView(providers, listLp);

        LinearLayout actions = Ui.row(activity);
        LinearLayout.LayoutParams actionsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(actionsLp, activity, 0, 14, 0, 0);
        root.addView(actions, actionsLp);

        TextView skip = Dialogs.pill(activity,
                rel == null ? "Close" : "Skip — install later",
                theme.surfaceHigh, theme.onBackground, Ui.R_ROW, 44);
        actions.addView(skip, new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        skip.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                finished = true;
                dismissNow();
                if (onClosed != null) {
                    onClosed.run();
                }
            }
        });

        ScrollView scroll = new ScrollView(activity);
        scroll.addView(root, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        setContentView(scroll);
        Dialogs.frame(this, root, activity, 480);
        // The offers answer first; the poll loop only paints afterwards.
        loadSources(false);
        root.post(new Runnable() {
            @Override
            public void run() {
                pollLoop.run();
            }
        });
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

    /** The provider offers, refreshing the cache when it is stale. */
    private void loadSources(final boolean force) {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return force ? Launcher.javaSourcesRefresh() : Launcher.javaSourcesGet();
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                try {
                    if (installSeen) {
                        // A repaint would drop the running row's progress.
                        return;
                    }
                    sources = raw == null ? new JSONObject() : new JSONObject(raw);
                    paint();
                    if (!force && sources.optBoolean("stale", false)) {
                        loadSources(true);
                    }
                } catch (Exception e) {
                    subtitle.setText("Could not load the provider offers.");
                }
            }
        });
    }

    private void paint() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        providers.removeAllViews();
        if (sources == null) {
            // The first harness frame polls before loadSources answers.
            return;
        }
        JSONArray offers = sources.optJSONArray("offers");
        String major = "";
        try {
            JSONObject check = new JSONObject(Launcher.javaPickerCheck(rel == null ? "" : rel,
                    gameVersion == null ? "" : gameVersion));
            if (rel != null) {
                offers = check.optJSONArray("recommended");
            }
            if (check.has("wanted_major") && !check.isNull("wanted_major")) {
                major = " — Java " + check.optInt("wanted_major", 17);
            }
        } catch (Exception ignored) {
            // the subtitle keeps the generic text
        }
        subtitle.setText(rel == null
                ? "Managed Java installs live in the JavaManager folder."
                : "Minecraft " + (gameVersion == null ? "" : gameVersion)
                + major + ". Pick a provider — or skip and pick one later "
                + "in Settings \u25B8 Java installation.");

        if (offers == null || offers.length() == 0) {
            providers.addView(Ui.text(activity,
                    "No provider offers cached yet — Refresh sources in "
                            + "Settings \u25B8 Java installation downloads them.",
                    13, theme.onSurfaceVariant, false), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return;
        }
        for (int i = 0; i < offers.length(); i++) {
            JSONObject offer = offers.optJSONObject(i);
            if (offer != null) {
                providers.addView(offerRow(theme, offer));
            }
        }
    }

    /** The row tag of an offer, matched against the install status. */
    private static String offerKey(JSONObject offer) {
        return offer.optString("provider", "") + "/" + offer.optString("version", "");
    }

    /** One offer card: provider, version + size, install progress on click. */
    private LinearLayout offerRow(final FolaTheme.Spec theme, final JSONObject offer) {
        final String provider = offer.optString("provider", "");
        LinearLayout row = Ui.row(activity);
        row.setBackground(Ui.ripple(activity, theme.surface, Ui.R_ROW));
        int pad = Ui.dp(activity, 12);
        row.setPadding(pad, pad, pad, pad);

        ImageView glyph = new ImageView(activity);
        glyph.setImageResource(R.drawable.ic_coffee);
        glyph.setColorFilter(theme.primary);
        row.addView(glyph, new LinearLayout.LayoutParams(
                Ui.dp(activity, 22), Ui.dp(activity, 22)));

        LinearLayout texts = Ui.column(activity, 0);
        LinearLayout.LayoutParams textsLp = new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        textsLp.leftMargin = Ui.dp(activity, 12);
        texts.addView(Ui.text(activity, providerLabel(provider), 14,
                theme.onBackground, true));
        String size = offer.optLong("size_mib", 0) > 0
                ? " \u00B7 " + offer.optLong("size_mib", 0) + " MiB" : "";
        texts.addView(Ui.text(activity,
                "Java " + offer.optString("version", "") + size,
                12, theme.onSurfaceVariant, false));
        row.addView(texts, textsLp);

        // The install progress bar (hidden until the provider is picked).
        final View track = new View(activity);
        track.setBackground(Ui.rounded(activity, theme.surfaceHighest, 2));
        LinearLayout.LayoutParams trackLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 84), Ui.dp(activity, 5));
        trackLp.gravity = Gravity.CENTER_VERTICAL;
        track.setVisibility(View.GONE);
        row.addView(track, trackLp);
        final View bar = new View(activity);
        bar.setBackground(Ui.rounded(activity, theme.primary, 2));
        LinearLayout.LayoutParams barLp = new LinearLayout.LayoutParams(0, Ui.dp(activity, 5));
        barLp.gravity = Gravity.CENTER_VERTICAL;
        bar.setVisibility(View.GONE);
        row.addView(bar, barLp);

        row.setTag(R.id.tag_provider, offerKey(offer));
        row.setTag(R.id.tag_progress_track, track);
        row.setTag(R.id.tag_progress_bar, bar);
        row.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                install(offer);
            }
        });
        return row;
    }

    private static String providerLabel(String provider) {
        if ("mojang".equals(provider)) {
            return "Mojang";
        }
        if ("azul".equals(provider)) {
            return "Azul";
        }
        if ("adoptium".equals(provider)) {
            return "Adoptium";
        }
        return provider;
    }

    /** Start the install; the poll loop paints the picked row's progress. */
    private void install(final JSONObject offer) {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.javaInstallStart(offer.optString("provider", ""),
                        offer.optString("version", ""));
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                JSONObject parsed = raw == null
                        ? new JSONObject() : parse(raw);
                if (parsed.optBoolean("ok")) {
                    disableRows(offerKey(offer));
                    installSeen = true;
                    ui.removeCallbacks(pollLoop);
                    pollLoop.run();
                } else {
                    subtitle.setText(parsed.optString("error",
                            "Could not start the install."));
                }
            }
        });
    }

    private void disableRows(String installing) {
        for (int i = 0; i < providers.getChildCount(); i++) {
            View row = providers.getChildAt(i);
            String tag = (String) row.getTag(R.id.tag_provider);
            View track = (View) row.getTag(R.id.tag_progress_track);
            View bar = (View) row.getTag(R.id.tag_progress_bar);
            if (track != null && bar != null) {
                boolean active = installing.equals(tag);
                track.setVisibility(active ? View.VISIBLE : View.GONE);
                bar.setVisibility(active ? View.VISIBLE : View.GONE);
                row.setClickable(false);
                row.setAlpha(active ? 1f : 0.45f);
            }
        }
    }

    private final Runnable pollLoop = new Runnable() {
        @Override
        public void run() {
            if (finished) {
                return;
            }
            if (Motion.seen) {
                // Harness renders settle one frame — paint the offers and
                // the provider states once; no live polling.
                paint();
                paintInstallStatusOnce();
                return;
            }
            FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                @Override
                public String run() throws Exception {
                    return Launcher.javaInstallStatus();
                }
            }, new FolaApp.Ui<String>() {
                @Override
                public void onUi(String raw) {
                    if (finished) {
                        return;
                    }
                    JSONObject status = raw == null
                            ? new JSONObject() : parse(raw);
                    if (!status.optBoolean("running", false)) {
                        if (!installSeen) {
                            return;
                        }
                        if (status.has("result") && !status.isNull("result")) {
                            installSucceeded(status.optJSONObject("result"),
                                    status.optString("provider", ""));
                        } else if (status.has("error") && !status.isNull("error")) {
                            subtitle.setText("Java install failed: "
                                    + status.optString("error", ""));
                            enableRows();
                        }
                        return;
                    }
                    installSeen = true;
                    paintProgress(status);
                    ui.postDelayed(pollLoop, POLL_MS);
                }
            });
        }
    };

    /** One status fetch + paint, no reschedule (the harness path). */
    private void paintInstallStatusOnce() {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.javaInstallStatus();
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                JSONObject status = raw == null
                        ? new JSONObject() : parse(raw);
                if (!status.optBoolean("running", false)
                        && status.has("result") && !status.isNull("result")) {
                    installSucceeded(status.optJSONObject("result"),
                            status.optString("provider", ""));
                }
            }
        });
    }

    private void paintProgress(JSONObject status) {
        float fraction = (float) status.optDouble("fraction", 0.0);
        for (int i = 0; i < providers.getChildCount(); i++) {
            View row = providers.getChildAt(i);
            if (!offerKey(status).equals(row.getTag(R.id.tag_provider))) {
                continue;
            }
            View track = (View) row.getTag(R.id.tag_progress_track);
            View bar = (View) row.getTag(R.id.tag_progress_bar);
            if (track == null || bar == null) {
                continue;
            }
            int width = Math.max(4, (int) (track.getWidth() * fraction));
            bar.setLayoutParams(new LinearLayout.LayoutParams(width, track.getLayoutParams().height));
        }
    }

    private void installSucceeded(JSONObject result, String provider) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        String version = result == null ? "" : result.optString("version", "");
        subtitle.setText("Java " + version + " installed"
                + (rel != null ? " — this instance will run on it." : "."));
        if (rel != null && result != null) {
            final String exe = result.optString("exe", "");
            if (!exe.isEmpty()) {
                // instanceSetJava takes a JSON string (or "null") — quote
                // the exe path so the bridge parses it as a String.
                final String quoted = JSONObject.quote(exe);
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.instanceSetJava(rel, quoted);
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        // recorded
                    }
                });
            }
        }
        ui.postDelayed(new Runnable() {
            @Override
            public void run() {
                finished = true;
                dismissNow();
                if (onClosed != null) {
                    onClosed.run();
                }
            }
        }, rel == null ? 300 : 900);
        enableRows();
    }

    private void enableRows() {
        for (int i = 0; i < providers.getChildCount(); i++) {
            View row = providers.getChildAt(i);
            row.setClickable(true);
            row.setAlpha(1f);
            View track = (View) row.getTag(R.id.tag_progress_track);
            View bar = (View) row.getTag(R.id.tag_progress_bar);
            if (track != null && bar != null) {
                track.setVisibility(View.GONE);
                bar.setVisibility(View.GONE);
            }
        }
    }

    private static JSONObject parse(String raw) {
        try {
            return new JSONObject(raw);
        } catch (Exception e) {
            return new JSONObject();
        }
    }
}
