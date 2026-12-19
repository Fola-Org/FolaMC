package org.fola.folamc;

import android.app.Activity;
import android.content.res.Configuration;
import android.graphics.Color;
import android.os.Bundle;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import org.fola.folamc.ui.DeviceProfile;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.LoginView;
import org.fola.folamc.ui.MainView;
import org.fola.folamc.ui.ModeSelectView;
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.SplashView;

/**
 * The FolaMC Android launcher — the RootView equivalent of the desktop
 * app. One activity hosts the whole screen machine (Splash -> Login ->
 * ModeSelect -> Main, with the fullscreen Settings and the dialogs layered
 * on top), and the Android back button replays the desktop Escape routes.
 *
 * Screen changes run the M3 shared-axis X transition (the desktop's
 * morphing hand-off): the outgoing screen slides/fades out while the
 * incoming one slides/fades in with the expressive spring curve.
 *
 * The launcher logic itself is not here: every piece of state (settings,
 * accounts, instances, catalog) is served from the shared launcher-core
 * crate through the Launcher JNI bridge, on worker threads.
 */
public final class MainActivity extends Activity {

    private FrameLayout root;
    private DeviceProfile profile;
    private View currentScreen;

    private SplashView splash;
    private LoginView login;
    private ModeSelectView modeSelect;
    private MainView main;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        FolaApp app = FolaApp.get();
        app.worker(new Runnable() {
            @Override
            public void run() {
                try {
                    // Pin the launcher data folder (dayz-mc) to the app's
                    // private storage before anything touches it.
                    Launcher.init(getFilesDir().getAbsolutePath());
                } catch (Throwable ignored) {
                    // Engine/Launcher natives missing: the UI shows a
                    // "library not loaded" card instead of crashing.
                }
                // Queue the loads only after init has pinned the data dir —
                // settings/accounts read the wrong home otherwise. These
                // still run on the shared worker pool (never the UI thread)
                // and deliver their results through FolaApp's callbacks.
                app.loadSettings(null);
                app.loadAccounts(null);
                app.loadVersionInfo();
            }
        });

        profile = DeviceProfile.of(getResources());

        root = new FrameLayout(this);
        root.setBackgroundColor(app.theme().background);
        root.setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        setContentView(root);

        // The desktop starts on Login under the splash; the splash then
        // falls away. Do the same: build Login first, cover it.
        showLogin();
        splash = new SplashView(this, new SplashView.Listener() {
            @Override
            public void onSplashFinished() {
                splash = null;
            }
        });
        root.addView(splash, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        profile = DeviceProfile.of(getResources());
        if (main != null) {
            main.applyProfile(profile);
        }
        if (modeSelect != null) {
            modeSelect.applyProfile(profile);
        }
    }

    @Override
    public void onBackPressed() {
        if (splash != null) {
            return;
        }
        if (main != null && main.onBack()) {
            return;
        }
        if (modeSelect != null) {
            // From mode select the desktop goes back to Login.
            showLogin();
            return;
        }
        super.onBackPressed();
    }

    // ----------------------------------------------------------------
    // Screens

    private void clearScreens() {
        root.removeAllViews();
        login = null;
        modeSelect = null;
        main = null;
        currentScreen = null;
    }

    /**
     * Mount `next` over `previous` with the shared-axis hand-off. On the
     * harness (Motion.seen) the swap is instant so renders are stable.
     */
    private void transition(View previous, View next, boolean forward) {
        if (next == null) {
            return;
        }
        root.addView(next, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        currentScreen = next;
        if (previous != null && previous != next && previous.getParent() == root) {
            if (Motion.seen) {
                root.removeView(previous);
            } else {
                Motion.screenOut(previous, forward);
                previous.postDelayed(new Runnable() {
                    @Override
                    public void run() {
                        if (previous.getParent() == root) {
                            root.removeView(previous);
                        }
                    }
                }, Motion.T_SPATIAL_FAST + 40);
            }
        }
        Motion.screenIn(next, forward);
    }

    /** Enter the Login screen (also the Logout destination). */
    public void showLogin() {
        View previous = currentScreen;
        clearScreens();
        root.setBackgroundColor(FolaApp.get().theme().background);
        login = new LoginView(this, new LoginView.Listener() {
            @Override
            public void onSignInFinished() {
                showModeSelect();
            }

            @Override
            public void onNotNow() {
                showModeSelect();
            }
        });
        transition(previous, login, false);
    }

    /** Enter the engine mode select (Java vs Rust cards). */
    public void showModeSelect() {
        View previous = currentScreen;
        clearScreens();
        root.setBackgroundColor(Color.parseColor("#09090C"));
        modeSelect = new ModeSelectView(this, profile, new ModeSelectView.Listener() {
            @Override
            public void onEngineChosen() {
                showMain();
            }
        });
        transition(previous, modeSelect, true);
    }

    /** Enter the launcher shell (topbar + adaptive nav + tabs). */
    public void showMain() {
        View previous = currentScreen;
        clearScreens();
        root.setBackgroundColor(FolaApp.get().theme().background);
        main = new MainView(this, profile);
        transition(previous, main, true);
        if (main != null) {
            main.setSelected(0, false);
        }
    }

    public DeviceProfile profile() {
        return profile;
    }
}
