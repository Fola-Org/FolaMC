package org.fola.folamc.ui;

import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;

import org.fola.folamc.Launcher;
import org.json.JSONObject;

import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Launcher-side application state: the worker pool every JNI call runs
 * on, the live theme, the settings document cache with instant
 * persistence, and the cached account state. The single activity owns
 * the screens; this object owns everything the screens share.
 */
public final class FolaApp {

    private static final String TAG = "FolaApp";

    /** A result callback that always runs back on the UI thread. */
    public interface Ui<T> {
        void onUi(T result);
    }

    /** A blocking launcher operation (the wrapper catches anything). */
    public interface LauncherCall<T> {
        T run() throws Exception;
    }

    /** worker job → UI deliverer (a named class: method generics cannot be
     * captured by anonymous classes at the javac 8 level the APK targets).
     * A null callback is legal — “fire and forget” — and is skipped. */
    private static final class CallJob<T> implements Runnable {
        private final Handler handler;
        private final LauncherCall<T> op;
        private final Ui<T> onUi;

        CallJob(Handler handler, LauncherCall<T> op, Ui<T> onUi) {
            this.handler = handler;
            this.op = op;
            this.onUi = onUi;
        }

        @Override
        public void run() {
            T result = null;
            try {
                result = op.run();
            } catch (Throwable t) {
                // UnsatisfiedLinkError, JSON errors, panics from the native
                // side — nothing may take the app down from a launcher call.
                Log.e(TAG, "launcher call failed", t);
            }
            final T safe = result;
            handler.post(new Runnable() {
                @Override
                public void run() {
                    if (onUi != null) {
                        onUi.onUi(safe);
                    }
                }
            });
        }
    }

    private static FolaApp instance;

    private final Handler main = new Handler(Looper.getMainLooper());
    /** The bridge-call pool. Non-final: the render harness swaps in a
     * same-thread executor so every call's UI callback lands before its
     * snapshot (the device keeps the fixed pool). */
    private ExecutorService workers = Executors.newFixedThreadPool(2);

    /** Keep in sync with DEFAULT_VERSION in src/version.rs (the source
     * the JNI versionInfo() answer and the APK versionName come from). */
    private String version = "23.12.26/1";
    private FolaTheme.Spec theme = FolaTheme.dark();
    private JSONObject settings = new JSONObject();
    private JSONObject accounts = new JSONObject();

    private FolaApp() {
    }

    /** The process-wide instance. */
    public static FolaApp get() {
        synchronized (FolaApp.class) {
            if (instance == null) {
                instance = new FolaApp();
            }
            return instance;
        }
    }

    // ── threads ───────────────────────────────────────────────────────────

    /**
     * Publish the visible screen to Discord Rich Presence — the Android
     * twin of the desktop's sync_discord_presence, fired on every tab /
     * section change. Safe on the UI thread (the native side is a
     * non-blocking mpsc send), and guarded so an older library without
     * the shim can never crash the UI — presence is optional sugar.
     */
    public static void discordScreen(String screen, String detail) {
        try {
            Launcher.discordSetScreen(screen, detail);
        } catch (Throwable ignored) {
            // older .so without the shim — the presence just stays stale
        }
    }

    /** Run on a worker thread (every Launcher.* JNI call is blocking). */
    public void worker(Runnable runnable) {
        workers.execute(runnable);
    }

    /** Hop back to the UI thread. */
    public void ui(Runnable runnable) {
        main.post(runnable);
    }

    /** Run a blocking launcher call on a worker, deliver on the UI thread. */
    public <T> void call(final LauncherCall<T> op, final Ui<T> onUi) {
        worker(new CallJob<T>(main, op, onUi));
    }

    /** The launcher version line (Launcher.versionInfo over JNI). */
    public String version() {
        return version;
    }

    /** Cache the version info (worker → UI; safe to call once at startup). */
    public void loadVersionInfo() {
        call(new LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                String raw = Launcher.versionInfo();
                JSONObject parsed = new JSONObject(raw);
                return parsed.optString("launcher", "23.12.26/1");
            }
        }, new Ui<String>() {
            @Override
            public void onUi(String result) {
                if (result != null && !result.isEmpty()) {
                    version = result;
                }
            }
        });
    }

    // ── theme ─────────────────────────────────────────────────────────────

    public FolaTheme.Spec theme() {
        return theme;
    }

    /** Resolve + cache the live theme from the settings document. */
    public void applyThemeFromSettings() {
        // The fallback is Baseline - the M3 default scheme
        // (#6750A4 / #D0BCFF), the seed every fresh install starts on.
        // Sage ivory and the other 18 palettes stay one tap away in
        // Settings ▸ Appearance.
        String themeId = optString(settings, "appearance", "theme", "baseline");
        String mode = optString(settings, "appearance", "mode", "dark");
        String contrast = optString(settings, "appearance", "contrast", "standard");
        theme = FolaTheme.specOf(themeId, mode, contrast);
    }

    // ── settings ───────────────────────────────────────────────────────────

    public JSONObject settings() {
        return settings;
    }

    /** Load settings.json through the JNI bridge (worker → UI). */
    public void loadSettings(final Ui<Boolean> onDone) {
        call(new LauncherCall<Boolean>() {
            @Override
            public Boolean run() throws Exception {
                String raw = Launcher.settingsGet();
                JSONObject parsed = new JSONObject(raw);
                if (parsed.has("error")) {
                    Log.e(TAG, "settingsGet: " + parsed.optString("error"));
                    return false;
                }
                settings = parsed;
                return true;
            }
        }, new Ui<Boolean>() {
            @Override
            public void onUi(Boolean ok) {
                if (Boolean.TRUE.equals(ok)) {
                    applyThemeFromSettings();
                }
                if (onDone != null) {
                    onDone.onUi(ok);
                }
            }
        });
    }

    /** Persist the (mutated) settings document; callback gets "ok". */
    public void saveSettings(final Ui<Boolean> onDone) {
        call(new LauncherCall<Boolean>() {
            @Override
            public Boolean run() throws Exception {
                String result = Launcher.settingsApply(settings.toString());
                JSONObject parsed = new JSONObject(result);
                return parsed.optBoolean("ok");
            }
        }, onDone);
    }

    // ── accounts ──────────────────────────────────────────────────────────

    public JSONObject accounts() {
        return accounts;
    }

    public void loadAccounts(final Ui<Boolean> onDone) {
        call(new LauncherCall<Boolean>() {
            @Override
            public Boolean run() throws Exception {
                String raw = Launcher.accountsState();
                JSONObject parsed = new JSONObject(raw);
                if (parsed.has("error")) {
                    Log.e(TAG, "accountsState: " + parsed.optString("error"));
                    return false;
                }
                accounts = parsed;
                return true;
            }
        }, onDone);
    }

    // ── small JSON helpers (settings.json paths) ───────────────────────────

    /** optString(section.field) with a default, null-safe. */
    public static String optString(JSONObject root, String section,
                                   String field, String fallback) {
        if (root == null) {
            return fallback;
        }
        JSONObject child = root.optJSONObject(section);
        if (child == null) {
            return fallback;
        }
        String value = child.optString(field, fallback);
        return value == null || value.isEmpty() ? fallback : value;
    }

    /** optJSONObject(section.field), null-safe. */
    public static JSONObject optObject(JSONObject root, String section,
                                       String field) {
        if (root == null) {
            return null;
        }
        JSONObject child = root.optJSONObject(section);
        return child == null ? null : child.optJSONObject(field);
    }

    /** optBoolean(section.field) with a default, null-safe. */
    public static boolean optBoolean(JSONObject root, String section,
                                      String field, boolean fallback) {
        if (root == null) {
            return fallback;
        }
        JSONObject child = root.optJSONObject(section);
        return child == null ? fallback : child.optBoolean(field, fallback);
    }

    /** optInt(section.field) with a default, null-safe. */
    public static int optInt(JSONObject root, String section,
                             String field, int fallback) {
        if (root == null) {
            return fallback;
        }
        JSONObject child = root.optJSONObject(section);
        return child == null ? fallback : child.optInt(field, fallback);
    }
}
