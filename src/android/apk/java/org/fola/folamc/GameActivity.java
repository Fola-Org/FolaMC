package org.fola.folamc;

import android.app.Activity;
import android.graphics.Typeface;
import android.os.Bundle;
import android.os.Handler;
import android.view.Gravity;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.ModeSelectView;
import org.fola.folamc.ui.Ui;
import org.json.JSONObject;

/**
 * The game host activity — the screen a running instance owns.
 *
 * The launcher logic runs in {@code MainActivity}; this activity is only
 * the game's surface, its session console and the stop control:
 *
 * - the {@link SurfaceView} is the window the engine's renderer will
 *   draw into (its hand-off point; the JVM itself does not need it);
 * - the console streams the engine's captured stdout (the same tail the
 *   instance details page shows after the session);
 * - Stop asks the VM to halt (see the engine docs: the in-process model
 *   exits the app with the game — the launcher restarts through
 *   Android's task stack).
 *
 * Opened from the instance details page's Play button with the
 * instance's rel path as the {@code rel} extra.
 */
public final class GameActivity extends Activity {

    /** The intent extra carrying the instance address ("Group/slug"). */
    public static final String EXTRA_REL = "rel";

    private static final int CONSOLE_POLL_MS = 600;
    private static final int CONSOLE_LINES = 220;

    private final Handler poll = new Handler();
    private String rel = "";
    private String instanceName = "";

    private TextView statusPill;
    private TextView statusText;
    private TextView console;
    private View stopButton;
    private boolean running = true;

    private final Runnable pollTask = new Runnable() {
        @Override
        public void run() {
            if (!running) {
                return;
            }
            refreshOnce();
            poll.postDelayed(this, CONSOLE_POLL_MS);
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        rel = getIntent().getStringExtra(EXTRA_REL);
        if (rel == null) {
            rel = "";
        }
        instanceName = rel.isEmpty() ? "Minecraft" : rel;

        FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout column = Ui.column(this, theme.background);
        column.setOrientation(LinearLayout.VERTICAL);

        // ── the status row ────────────────────────────────────────────
        LinearLayout statusRow = Ui.row(this);
        int pad = Ui.dp(this, 16);
        statusRow.setPadding(pad, pad, pad, Ui.dp(this, 8));

        LinearLayout titleColumn = Ui.column(this, 0);
        TextView title = Ui.text(this, instanceName, 16,
                theme.onBackground, true);
        titleColumn.addView(title);
        statusText = Ui.text(this, "Starting the engine…", 12,
                theme.onSurfaceVariant, false);
        titleColumn.addView(statusText, Ui.margins(
                Ui.linear(0, -2), this, 0, 2, 0, 0));

        statusRow.addView(titleColumn, new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f));
        statusPill = Ui.pill(this, "…",
                theme.onPrimaryContainer, theme.primaryContainer);
        statusRow.addView(statusPill, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));
        column.addView(statusRow, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));

        // ── the surface slot ──────────────────────────────────────────
        // The renderer's window. It mounts now so the engine's graphics
        // phase has its hand-off point the day it lands — and the
        // hand-off itself is live: every surfaceCreated parks the real
        // ANativeWindow where the bridge reads it, surfaceDestroyed
        // releases and forgets it.
        SurfaceView surface = new SurfaceView(this);
        surface.getHolder().addCallback(new SurfaceHolder.Callback() {
            @Override
            public void surfaceCreated(SurfaceHolder holder) {
                // The graphics bridge consumes the ANativeWindow; the
                // guarded object form extracts it from the live Surface.
                try {
                    Launcher.gameSetSurfaceObject(holder.getSurface());
                } catch (Throwable ignored) {
                    // older .so without the object shim — forget plainly
                    try {
                        Launcher.gameSetSurface(0L);
                    } catch (Throwable alsoIgnored) {
                        // nothing to hand off either way
                    }
                }
            }

            @Override
            public void surfaceChanged(SurfaceHolder holder, int format,
                    int width, int height) {
            }

            @Override
            public void surfaceDestroyed(SurfaceHolder holder) {
                // Release the held reference and park 0 (no window).
                try {
                    Launcher.gameSetSurfaceObject(null);
                } catch (Throwable ignored) {
                    try {
                        Launcher.gameSetSurface(0L);
                    } catch (Throwable alsoIgnored) {
                        // same
                    }
                }
            }
        });
        column.addView(surface, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        // ── the console overlay ─────────────────────────────────────
        console = new TextView(this);
        console.setTextSize(11);
        console.setTypeface(Typeface.MONOSPACE);
        console.setTextColor(theme.onSurfaceVariant);
        console.setPadding(pad, Ui.dp(this, 10), pad, Ui.dp(this, 10));
        console.setText("The engine log starts when the JVM boots.");

        ScrollView scroller = new ScrollView(this);
        scroller.setBackgroundColor(theme.surfaceHigh);
        scroller.setFillViewport(true);
        scroller.addView(console, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));
        column.addView(scroller, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(this, 220)));

        // ── the stop row ─────────────────────────────────────────────
        LinearLayout stopRow = Ui.row(this, theme.surface);
        stopRow.setGravity(Gravity.CENTER_VERTICAL);
        stopRow.setPadding(pad, Ui.dp(this, 8), pad, Ui.dp(this, 12));
        stopButton = ModeSelectView.pillButton(this, "Stop the game",
                theme.primary, theme.onPrimary, 20);
        stopRow.addView(stopButton, new LinearLayout.LayoutParams(
                0, Ui.dp(this, 44), 1f));
        stopButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                setStoppedUi("Stopping…");
                FolaApp.get().worker(new Runnable() {
                    @Override
                    public void run() {
                        try {
                            Launcher.gameStop();
                        } catch (Throwable ignored) {
                            // The bridge's answer arrives through status.
                        }
                    }
                });
            }
        });
        column.addView(stopRow, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));

        setContentView(column);
        refreshOnce();
        poll.postDelayed(pollTask, CONSOLE_POLL_MS);
    }

    @Override
    public void onBackPressed() {
        // Back stays on the session (the console is the way to watch the
        // JVM boot); Stop is the way out.
    }

    @Override
    protected void onDestroy() {
        running = false;
        poll.removeCallbacks(pollTask);
        super.onDestroy();
    }

    /** One status + console refresh (the poll task and open both call it). */
    private void refreshOnce() {
        FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                String statusJson;
                String logJson;
                try {
                    statusJson = Launcher.gameStatus();
                    logJson = Launcher.gameLogTail(CONSOLE_LINES);
                } catch (Throwable t) {
                    return; // bridge missing: the pill already says so
                }
                final String status = statusJson;
                final String log = logJson;
                FolaApp.get().ui(new Runnable() {
                    @Override
                    public void run() {
                        paint(status, log);
                    }
                });
            }
        });
    }

    private void paint(String statusJson, String logJson) {
        FolaTheme.Spec theme = FolaApp.get().theme();
        try {
            JSONObject status = new JSONObject(statusJson);
            String phase = status.optString("phase", "idle");
            String message = status.optString("message", "");
            String name = status.optString("name", "");
            if (!name.isEmpty()) {
                instanceName = name;
            }
            String jre = status.optString("jre", "");
            boolean fallback = status.optBoolean("renderer_fallback", false);

            String pill = "Idle";
            int pillInk = theme.onSurfaceVariant;
            int pillBack = theme.surfaceHigh;
            if ("launching".equals(phase)) {
                pill = "Starting";
                pillInk = theme.onSurfaceVariant;
                pillBack = theme.surfaceHigh;
            } else if ("running".equals(phase)) {
                pill = "Running";
                pillInk = theme.onPrimaryContainer;
                pillBack = theme.primaryContainer;
            } else if ("exited".equals(phase)) {
                pill = "Exited";
                pillInk = theme.onSurfaceVariant;
                pillBack = theme.surfaceHigh;
            } else if ("failed".equals(phase)) {
                pill = "Failed";
                pillInk = theme.onErrorContainer;
                pillBack = theme.errorContainer;
            }
            statusPill.setText(pill);
            statusPill.setTextColor(pillInk);
            statusPill.setBackgroundColor(pillBack);

            StringBuilder line = new StringBuilder(instanceName);
            if (!jre.isEmpty()) {
                line.append("  ·  ").append(jre);
            }
            if (fallback) {
                line.append("  ·  gl4es fallback");
            }
            if (!message.isEmpty()) {
                line.append("  ·  ").append(message);
            }
            statusText.setText(line.toString());
            running = !"idle".equals(phase) && !"exited".equals(phase)
                    && !"failed".equals(phase);
        } catch (Exception ignored) {
            // A malformed envelope never crashes the session view.
        }
        try {
            JSONObject log = new JSONObject(logJson);
            StringBuilder text = new StringBuilder();
            org.json.JSONArray lines = log.optJSONArray("lines");
            if (lines != null) {
                for (int i = 0; i < lines.length(); i++) {
                    if (text.length() > 0) {
                        text.append('\n');
                    }
                    text.append(lines.optString(i, ""));
                }
            }
            if (text.length() > 0) {
                console.setText(text.toString());
                console.setTextColor(FolaApp.get().theme().onBackground);
            }
        } catch (Exception ignored) {
            // Same rule: the console never crashes the session.
        }
    }

    private void setStoppedUi(String note) {
        statusText.setText(note);
    }
}
