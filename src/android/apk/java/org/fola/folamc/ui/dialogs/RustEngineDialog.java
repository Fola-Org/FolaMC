package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.PackageInstaller;
import android.os.Handler;
import android.os.Looper;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.animation.ValueAnimator;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.ModeSelectView;
import org.fola.folamc.ui.Ui;

import org.json.JSONObject;

import java.io.FileInputStream;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * The Rust engine on this device: Horizon as a separate Android app.
 *
 * <p>Android cannot run a downloaded program, so the Rust edition arrives
 * as a signed, installable build: the launcher downloads it from the
 * engine's release channel, checks its SHA-256 and signature, keeps the
 * APK in its private folder, and hands it to Android's package installer.
 * Play then starts the installed app. Nothing of the engine is linked
 * into FolaMC — it keeps its own license as a separate program.</p>
 *
 * <p>The download runs in the engine with a polled progress; the bar
 * animates between polls.</p>
 */
public final class RustEngineDialog extends Dialog {

    /**
     * The application id of the Android engine build. The build published
     * on the engine channel must use it (see src/android/README.md).
     */
    public static final String ENGINE_PACKAGE = "org.fola.horizon";

    private static final int POLL_MS = 250;

    private final Activity activity;
    private final Handler poll = new Handler(Looper.getMainLooper());
    private final Runnable pollTask = new Runnable() {
        @Override
        public void run() {
            refreshInstall();
        }
    };

    private TextView statusLine;
    private TextView latestLine;
    private FrameLayout progressTrack;
    private View progressFill;
    private TextView progressLabel;
    private View primaryButton;
    private View secondaryButton;
    private View installButton;
    private String installing = "";
    private String latestVersion = "";
    private boolean installed;
    private String installedVersion = "";
    private BroadcastReceiver receiver;
    private boolean shown;

    public RustEngineDialog(Activity activity) {
        super(activity);
        this.activity = activity;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout root = Ui.column(activity, 0);

        TextView title = Ui.text(activity, "Rust engine", 20, theme.onBackground, true);
        root.addView(title, Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));
        TextView intro = Ui.text(activity,
                "Horizon is a separate Android app. The launcher downloads the signed build, "
                        + "verifies it and Android's installer sets it up; Play then starts it.",
                13, theme.onSurfaceVariant, false);
        intro.setPadding(0, Ui.dp(activity, 6), 0, Ui.dp(activity, 12));
        root.addView(intro, Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));

        statusLine = Ui.text(activity, "Checking this device…", 14, theme.onBackground, true);
        root.addView(statusLine, Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));
        latestLine = Ui.text(activity, "", 12, theme.onSurfaceVariant, false);
        latestLine.setPadding(0, Ui.dp(activity, 4), 0, Ui.dp(activity, 12));
        root.addView(latestLine, Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));

        progressTrack = new FrameLayout(activity);
        progressTrack.setBackground(Ui.rounded(activity, theme.surfaceHigh, 4));
        progressFill = new View(activity);
        progressFill.setBackground(Ui.rounded(activity, theme.primary, 4));
        progressTrack.addView(progressFill, new FrameLayout.LayoutParams(0,
                ViewGroup.LayoutParams.MATCH_PARENT));
        progressTrack.addOnLayoutChangeListener(new View.OnLayoutChangeListener() {
            @Override
            public void onLayoutChange(View v, int left, int top, int right, int bottom,
                    int oldLeft, int oldTop, int oldRight, int oldBottom) {
                Object wanted = progressTrack.getTag();
                if (wanted instanceof Float && right - left != oldRight - oldLeft) {
                    setProgress((Float) wanted, progressLabel.getText().toString());
                }
            }
        });
        root.addView(progressTrack, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 8)));
        progressLabel = Ui.text(activity, "", 12, theme.onSurfaceVariant, false);
        progressLabel.setPadding(0, Ui.dp(activity, 6), 0, 0);
        root.addView(progressLabel, Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout actions = Ui.row(activity);
        actions.setPadding(0, Ui.dp(activity, 16), 0, 0);
        installButton = ModeSelectView.pillButton(activity, "Install", theme.primary,
                theme.onPrimary, 16);
        actions.addView(installButton, new LinearLayout.LayoutParams(0, Ui.dp(activity, 44), 1f));
        installButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                installApk();
            }
        });
        primaryButton = ModeSelectView.pillButton(activity, "Download", theme.secondaryContainer,
                theme.onSecondaryContainer, 16);
        LinearLayout.LayoutParams gap = new LinearLayout.LayoutParams(Ui.dp(activity, 8), 1);
        actions.addView(new View(activity), gap);
        actions.addView(primaryButton, new LinearLayout.LayoutParams(0, Ui.dp(activity, 44), 1f));
        primaryButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (installed) {
                    play();
                } else if (!latestVersion.isEmpty()) {
                    startDownload();
                }
            }
        });
        secondaryButton = ModeSelectView.pillButton(activity, "Close", theme.surfaceHigh,
                theme.onSurfaceVariant, 16);
        actions.addView(secondaryButton, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44)));
        secondaryButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                Dialogs.close(RustEngineDialog.this);
            }
        });
        root.addView(actions, Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));

        setContentView(Dialogs.card(activity, root));
        Dialogs.frame(this, root, activity, 480);
        setProgress(0f, "");
        installButton.setVisibility(View.GONE);
    }

    @Override
    public void show() {
        super.show();
        shown = true;
        Motion.popIn(getWindow().getDecorView());
        refreshState();
        poll.postDelayed(pollTask, POLL_MS);
    }

    @Override
    public void dismiss() {
        shown = false;
        poll.removeCallbacks(pollTask);
        if (receiver != null) {
            try {
                activity.unregisterReceiver(receiver);
            } catch (Throwable ignored) {
                // not registered
            }
            receiver = null;
        }
        super.dismiss();
    }

    private void refreshState() {
        FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                final String json;
                try {
                    json = Launcher.rustEngineState();
                } catch (Throwable t) {
                    return;
                }
                FolaApp.get().ui(new Runnable() {
                    @Override
                    public void run() {
                        paintState(json);
                    }
                });
            }
        });
    }

    private void paintState(String json) {
        FolaTheme.Spec theme = FolaApp.get().theme();
        try {
            JSONObject state = new JSONObject(json);
            installedVersion = state.optString("installed_version", "");
            installed = !installedVersion.isEmpty();
            JSONObject latest = state.optJSONObject("latest");
            if (latest != null) {
                latestVersion = latest.optString("version", "");
                long size = latest.optLong("size", 0);
                latestLine.setText("Latest build: " + latestVersion + " (" + (size / (1024 * 1024))
                        + " MB) from " + state.optString("source", ""));
            } else {
                latestLine.setText(state.optString("error", "No Android build is published on the engine channel yet."));
            }
            statusLine.setText(installed
                    ? "Installed: " + installedVersion
                    : "Not installed on this device");
            installButton.setVisibility(installed ? View.VISIBLE : View.GONE);
            if (!installing.isEmpty()) {
                primaryButton.setAlpha(0.5f);
                setButtonLabel(primaryButton, "Downloading…");
            } else if (installed) {
                primaryButton.setAlpha(1f);
                setButtonLabel(primaryButton, "Open");
            } else {
                primaryButton.setAlpha(latestVersion.isEmpty() ? 0.5f : 1f);
                setButtonLabel(primaryButton, "Download");
            }
        } catch (Exception e) {
            statusLine.setText("The engine state could not be read.");
        }
        int pad = Ui.dp(activity, 22);
        statusLine.setPadding(0, 0, 0, pad / 3);
    }

    private void startDownload() {
        if (latestVersion.isEmpty() || !installing.isEmpty()) {
            return;
        }
        installing = latestVersion;
        final String version = latestVersion;
        FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                try {
                    Launcher.rustEngineInstallStart(version);
                } catch (Throwable t) {
                    installing = "";
                }
            }
        });
        primaryButton.setAlpha(0.5f);
        setButtonLabel(primaryButton, "Downloading…");
        setProgress(0f, "Starting the download…");
    }

    private void refreshInstall() {
        if (!shown) {
            return;
        }
        poll.postDelayed(pollTask, POLL_MS);
        if (installing.isEmpty()) {
            return;
        }
        FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                final String json;
                try {
                    json = Launcher.rustEngineInstallStatus();
                } catch (Throwable t) {
                    return;
                }
                FolaApp.get().ui(new Runnable() {
                    @Override
                    public void run() {
                        paintInstall(json);
                    }
                });
            }
        });
    }

    private void paintInstall(String json) {
        try {
            JSONObject state = new JSONObject(json);
            if (!installing.equals(state.optString("version", ""))) {
                return;
            }
            boolean running = state.optBoolean("running", false);
            long done = state.optLong("done", 0);
            long total = state.optLong("total", 0);
            String error = state.optString("error", "");
            if (!error.isEmpty() && !error.equals("null")) {
                installing = "";
                setProgress(0f, "");
                statusLine.setText("The download failed: " + error);
                primaryButton.setAlpha(1f);
                setButtonLabel(primaryButton, "Download");
                return;
            }
            if (running) {
                float fraction = total > 0 ? (float) done / (float) total : 0f;
                setProgress(fraction, (done / (1024 * 1024)) + " / "
                        + (total / (1024 * 1024)) + " MB");
                return;
            }
            installing = "";
            setProgress(1f, "Verified");
            installed = true;
            installedVersion = state.optString("version", installedVersion);
            refreshState();
        } catch (Exception e) {
            // a later poll repaints
        }
    }

    private static void setButtonLabel(View button, String label) {
        if (button instanceof TextView) {
            ((TextView) button).setText(label);
        }
    }

    private void setProgress(float fraction, String label) {
        progressLabel.setText(label);
        final int trackWidth = progressTrack.getWidth();
        final int target = trackWidth > 0 ? Math.round(trackWidth * fraction) : 0;
        ValueAnimator animator = ValueAnimator.ofInt(progressFill.getWidth(), target);
        animator.setDuration(Motion.T_EFFECTS);
        animator.setInterpolator(Motion.EXPRESSIVE_EFFECTS);
        animator.addUpdateListener(new ValueAnimator.AnimatorUpdateListener() {
            @Override
            public void onAnimationUpdate(ValueAnimator animation) {
                int width = (Integer) animation.getAnimatedValue();
                progressFill.getLayoutParams().width = width;
                progressFill.requestLayout();
            }
        });
        animator.start();
        progressTrack.setTag(fraction);
    }

    private void installApk() {
        if (installedVersion.isEmpty()) {
            return;
        }
        FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                String apk = "";
                try {
                    apk = new JSONObject(Launcher.rustEngineApk(installedVersion)).optString("apk", "");
                } catch (Throwable ignored) {
                    // reported below
                }
                final String path = apk;
                FolaApp.get().ui(new Runnable() {
                    @Override
                    public void run() {
                        handToInstaller(path);
                    }
                });
            }
        });
    }

    private void handToInstaller(String path) {
        if (path.isEmpty()) {
            statusLine.setText("The engine's APK is not in the private folder.");
            return;
        }
        try {
            PackageInstaller installer = activity.getPackageManager().getPackageInstaller();
            PackageInstaller.SessionParams params =
                    new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
            int sessionId = installer.createSession(params);
            PackageInstaller.Session session = installer.openSession(sessionId);
            try {
                OutputStream out = session.openWrite("engine.apk", 0, -1);
                try {
                    InputStream in = new FileInputStream(path);
                    try {
                        byte[] buffer = new byte[1 << 16];
                        int read;
                        while ((read = in.read(buffer)) > 0) {
                            out.write(buffer, 0, read);
                        }
                        session.fsync(out);
                    } finally {
                        in.close();
                    }
                } finally {
                    out.close();
                }
                registerResult(sessionId);
                Intent intent = new Intent("org.fola.folamc.RUST_ENGINE_INSTALL_RESULT");
                intent.setPackage(activity.getPackageName());
                android.app.PendingIntent pending = android.app.PendingIntent.getBroadcast(
                        activity, sessionId, intent, android.app.PendingIntent.FLAG_UPDATE_CURRENT);
                session.commit(pending.getIntentSender());
                statusLine.setText("Android's installer takes over from here.");
            } finally {
                session.close();
            }
        } catch (Throwable t) {
            statusLine.setText("The installer could not be started: " + t.getMessage());
        }
    }

    private void registerResult(final int sessionId) {
        receiver = new BroadcastReceiver() {
            @Override
            public void onReceive(Context context, Intent intent) {
                int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS,
                        PackageInstaller.STATUS_FAILURE);
                if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
                    Intent confirm = intent.getParcelableExtra(Intent.EXTRA_INTENT);
                    if (confirm != null) {
                        activity.startActivity(confirm);
                    }
                } else if (status == PackageInstaller.STATUS_SUCCESS) {
                    statusLine.setText("Installed. Open starts the Rust engine.");
                    Motion.bouncyIn(installButton, 0);
                } else {
                    statusLine.setText("The install did not finish ("
                            + intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) + ").");
                }
            }
        };
        activity.registerReceiver(receiver,
                new IntentFilter("org.fola.folamc.RUST_ENGINE_INSTALL_RESULT"));
    }

    private void play() {
        Intent launch = activity.getPackageManager().getLaunchIntentForPackage(ENGINE_PACKAGE);
        if (launch == null) {
            statusLine.setText("The engine app (" + ENGINE_PACKAGE + ") is not installed on this device.");
            return;
        }
        activity.startActivity(launch);
        dismiss();
    }
}
