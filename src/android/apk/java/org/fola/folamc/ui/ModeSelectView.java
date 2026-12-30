package org.fola.folamc.ui;

import android.app.Activity;
import android.content.Context;
import android.graphics.Color;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.json.JSONObject;

/**
 * The engine mode select — the Rust vs Java split cards, in the desktop's
 * exact colors: Rust the deep red-brown card, Java the indigo one. On
 * phones the cards stack (side by side on tablets), and choosing Java
 * persists engine=java through the shared settings code, exactly like
 * ModeSelectView on the desktop, then enters the launcher shell.
 *
 * Size by device: two panes on tablets/landscape, stacked cards on
 * phones; the copy column re-flows on config changes (applyProfile).
 */
public final class ModeSelectView extends ScrollView {

    public interface Listener {
        void onEngineChosen();
    }

    private final Activity activity;
    private DeviceProfile profile;
    private final Listener listener;

    private LinearLayout cards;

    public ModeSelectView(Activity activity, DeviceProfile profile, Listener listener) {
        super(activity);

        // Discord Rich Presence parity: the desktop's RootView publishes
        // Activity::mode_select() when the engine picker mounts.
        FolaApp.discordScreen("mode_select", "");
        this.activity = activity;
        this.profile = profile;
        this.listener = listener;

        setFillViewport(true);
        setBackgroundColor(Color.parseColor("#09090C"));
        build();
    }

    /** Re-flow on rotation/fold (called from the activity). */
    public void applyProfile(DeviceProfile newProfile) {
        if (newProfile == null) {
            return;
        }
        this.profile = newProfile;
        removeAllViews();
        build();
    }

    private void build() {
        LinearLayout content = Ui.column(activity, 0);
        int hpad = Ui.dp(activity, profile.isTwoPane() ? 48 : 24);
        SafeInsets.pad(content, hpad, Ui.dp(activity, 32), hpad, Ui.dp(activity, 32),
                SafeInsets.TOP | SafeInsets.BOTTOM | SafeInsets.SIDES);

        TextView title = Ui.text(activity, "Choose your engine", 28, 0xFFE6E0E9, true);
        content.addView(title);
        TextView subtitle = Ui.text(activity,
                "FolaMC launches Minecraft: Java Edition — and is Rust-engine ready.",
                14, 0xFFCAC4D0, false);
        LinearLayout.LayoutParams subLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(subLp, activity, 0, 4, 0, 24);
        subtitle.setLineSpacing(Ui.dp(activity, 2), 1f);
        content.addView(subtitle, subLp);

        cards = new LinearLayout(activity);
        cards.setOrientation(profile.isTwoPane()
                ? LinearLayout.HORIZONTAL : LinearLayout.VERTICAL);
        content.addView(cards, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        cards.addView(engineCard(false), cardLp());
        if (profile.isTwoPane()) {
            View spacer = new View(activity);
            cards.addView(spacer, new LinearLayout.LayoutParams(
                    Ui.dp(activity, 20), 0));
        } else {
            // A plain 20dp gap — no weight, so it cannot eat the leftover
            // height and push the cards out of the viewport.
            View spacer = new View(activity);
            cards.addView(spacer, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 20)));
        }
        cards.addView(engineCard(true), cardLp());

        addView(content, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        // The cards rise in sequence (the desktop's staggered entrances).
        Motion.stagger(cards, 90);
    }

    private LinearLayout.LayoutParams cardLp() {
        // In a VERTICAL LinearLayout (phones) weight shares out *height* and
        // a width of 0 collapses the card to nothing, so the cards must match
        // the parent width. Only the two-pane (horizontal) row uses weight to
        // split the width between the two cards.
        LinearLayout.LayoutParams lp = profile.isTwoPane()
                ? new LinearLayout.LayoutParams(
                        0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
                : new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(lp, activity, 0, 0, 0, 8);
        return lp;
    }

    /** One engine card: {@code java} selects the Java launcher shell. */
    private LinearLayout engineCard(final boolean java) {
        int cardBg = java ? 0xFF14192A : 0xFF241311;
        int hero = java ? 0xFF28418F : 0xFF7A261E;
        int buttonBg = java ? 0xFFB4C5FF : 0xFFFFB4A8;
        int titleColor = java ? 0xFFDEE1F9 : 0xFFF5DDDA;
        int bodyColor = java ? 0xFFC2C6DC : 0xFFDCC1BD;
        int buttonInk = java ? 0xFF002A78 : 0xFF690005;

        LinearLayout card = Ui.column(activity, 0);
        card.setBackground(Ui.rounded(activity, cardBg, 32));
        int pad = Ui.dp(activity, 20);
        card.setPadding(pad, pad, pad, pad);

        // The hero tile with the engine logo — the real marks, not letters:
        // the Rust logo (the programming language's gear mark) for the Rust
        // engine, and the Minecraft grass block for the Java Edition card.
        // The grass block ships in res/raw (the build script copies that
        // directory; it compiles drawable XML only), so it is decoded here the
        // same way the preset skins are.
        FrameLayout heroTile = new FrameLayout(activity);
        heroTile.setBackground(Ui.rounded(activity, hero, 20));
        int heroSize = Ui.dp(activity, 64);
        android.widget.ImageView logo = new android.widget.ImageView(activity);
        if (java) {
            android.graphics.Bitmap block = android.graphics.BitmapFactory.decodeResource(
                    activity.getResources(), R.raw.grass_block);
            logo.setImageBitmap(block);
        } else {
            logo.setImageResource(R.drawable.ic_rust);
        }
        logo.setScaleType(android.widget.ImageView.ScaleType.FIT_CENTER);
        int logoInset = Ui.dp(activity, java ? 8 : 12);
        FrameLayout.LayoutParams logoLp = new FrameLayout.LayoutParams(
                heroSize - 2 * logoInset, heroSize - 2 * logoInset, Gravity.CENTER);
        logo.setLayoutParams(logoLp);
        heroTile.addView(logo, logoLp);
        logo.setContentDescription(java ? "Minecraft grass block" : "Rust logo");
        card.addView(heroTile, new LinearLayout.LayoutParams(heroSize, heroSize));

        TextView name = Ui.text(activity,
                java ? "Minecraft: Java Edition" : "Rust engine",
                20, titleColor, true);
        LinearLayout.LayoutParams nameLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(nameLp, activity, 0, 16, 0, 4);
        card.addView(name, nameLp);

        TextView body = Ui.text(activity, java
                ? "The full FolaMC launcher: instances, Modrinth discovery, skins "
                        + "and accounts for Minecraft: Java Edition, powered by the "
                        + "mobile Java engine."
                : "The Rust engine runs the game natively on device. The engine "
                        + "itself ships as a separate build \u2014 the launcher stores "
                        + "your choice and its options.",
                14, bodyColor, false);
        body.setLineSpacing(Ui.dp(activity, 2), 1f);
        card.addView(body, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The choose action — a full-width tonal pill, never the platform
        // Button chrome.
        TextView choose = pillButton(activity,
                java ? "Use the Java launcher" : "Select the Rust engine",
                buttonBg, buttonInk, 24);
        LinearLayout.LayoutParams chooseLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52));
        Ui.margins(chooseLp, activity, 0, 16, 0, 0);
        card.addView(choose, chooseLp);
        choose.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                pick(java ? "java" : "rust", java);
            }
        });
        Motion.press(choose);

        return card;
    }

    /** A tonal pill button: ripple + press-scale, no platform chrome. */
    public static TextView pillButton(Context c, String label,
                                      int background, int ink, int radiusDp) {
        TextView button = new TextView(c);
        button.setText(label);
        button.setAllCaps(false);
        Ui.size(button, 15);
        button.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
        button.setTextColor(ink);
        button.setGravity(Gravity.CENTER);
        // One line, clipped at the end: "Continue as <e-mail>" must never
        // wrap inside the 52dp pill.
        Ui.ellipsis(button);
        // Keep the label off the pill's rounded ends — wrap-width pills
        // (the login actions) otherwise read as clipped at both edges.
        int hpad = Ui.dp(c, 20);
        int vpad = Ui.dp(c, 12);
        button.setPadding(hpad, vpad, hpad, vpad);
        button.setBackground(Ui.ripple(c, background, radiusDp));
        Motion.press(button);
        return button;
    }

    /** Persist the engine choice through the shared settings code, and
     *  write the launcher.conf ENGINEPAGE_SELECTED flag right next to it —
     *  the desktop's two writes in one pick. */
    private void pick(final String engine, final boolean enterShell) {
        FolaApp app = FolaApp.get();
        try {
            JSONObject settings = app.settings();
            settings.putOpt("engine", engine);
        } catch (Exception ignored) {
            // settings stays as loaded
        }
        app.saveSettings(new FolaApp.Ui<Boolean>() {
            @Override
            public void onUi(Boolean ok) {
                // The conf flag is a plain file write — the worker pool.
                app.worker(new Runnable() {
                    @Override
                    public void run() {
                        try {
                            Launcher.confSetEnginepageSelected(true);
                        } catch (Throwable ignored) {
                            // older .so without the shim — the conf flag
                            // is bookkeeping only, never fatal
                        }
                    }
                });
                if (enterShell) {
                    listener.onEngineChosen();
                }
            }
        });
    }

    static String engineName(Context c, String engine) {
        return "rust".equals(engine) ? "Rust" : "Java";
    }
}
