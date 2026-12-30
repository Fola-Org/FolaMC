package org.fola.folamc.ui;

import android.app.Activity;
import android.graphics.Color;
import android.os.Handler;
import android.os.Looper;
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
 * The Login screen — the Android voice of the desktop's login card: the
 * Microsoft-purple identity (four-square logo, #5B5FC7 CTA), the two-page
 * card (Welcome -> device-code), and the premium-gated offline entry.
 *
 * The device-code flow runs over the Launcher JNI bridge: start a code on
 * a worker, show it in the purple card, poll once per interval on the UI
 * clock. Sign-in state (session.json + Users/) is saved by the same Rust
 * code the desktop uses.
 */
public final class LoginView extends ScrollView {

    /** Host callbacks. */
    public interface Listener {
        void onSignInFinished();
        void onNotNow();
    }

    private final Activity activity;
    private final Listener listener;
    private final FolaTheme.Spec theme;
    private final Handler main = new Handler(Looper.getMainLooper());
    private DeviceProfile profile;

    private LinearLayout card;
    private LinearLayout welcomePage;
    private LinearLayout msPage;
    private TextView continueAs;
    private TextView msCode;
    private TextView msStatus;

    // Device-flow state.
    private String deviceCode;
    private int pollIntervalSec = 5;
    private boolean polling;
    private final Runnable pollTick = new Runnable() {
        @Override
        public void run() {
            pollOnce();
        }
    };

    public LoginView(Activity activity, Listener listener) {
        super(activity);
        this.activity = activity;
        this.listener = listener;
        this.theme = FolaApp.get().theme();
        this.profile = DeviceProfile.of(activity.getResources());

        // Discord Rich Presence parity: the desktop's RootView publishes
        // Activity::login() the moment the login screen mounts.
        FolaApp.discordScreen("login", "");

        setFillViewport(true);
        setBackgroundColor(theme.background);
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        FrameLayout wrapper = new FrameLayout(activity);
        wrapper.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        card = Ui.column(activity, theme.surface);
        card.setBackground(Ui.rounded(activity, theme.surface, 24));
        int pad = Ui.dp(activity, 24);
        card.setPadding(pad, pad, pad, pad);

        FrameLayout.LayoutParams cardLp = new FrameLayout.LayoutParams(
                activity.getResources() == null ? ViewGroup.LayoutParams.MATCH_PARENT
                        : Ui.fitWidthPx(activity, profile.loginCardWidthDp(), 16),
                ViewGroup.LayoutParams.WRAP_CONTENT);
        cardLp.gravity = Gravity.CENTER;
        wrapper.addView(card, cardLp);
        SafeInsets.pad(wrapper, 0, 0, 0, 0,
                SafeInsets.TOP | SafeInsets.BOTTOM | SafeInsets.SIDES);

        buildWelcomePage();
        buildMsPage();
        card.addView(welcomePage);
        msPage.setVisibility(View.GONE);
        card.addView(msPage);

        addView(wrapper, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        refreshIdentity();

        // The card rises into place (the splash hands off to it).
        Motion.riseIn(card, 120);
    }

    /**
     * Re-flow the login card width on rotation/fold. The welcome/device-code
     * pages and the polling state stay mounted, so the device-code flow is
     * never reset by a configuration change.
     */
    public void applyProfile(DeviceProfile newProfile) {
        if (newProfile == null) {
            return;
        }
        this.profile = newProfile;
        if (card == null) {
            return;
        }
        ViewGroup.LayoutParams lp = card.getLayoutParams();
        if (lp == null) {
            return;
        }
        int width = activity.getResources() == null
                ? ViewGroup.LayoutParams.MATCH_PARENT
                : Ui.fitWidthPx(activity, profile.loginCardWidthDp(), 16);
        if (lp.width != width) {
            lp.width = width;
            card.setLayoutParams(lp);
        }
    }

    // ----------------------------------------------------------------
    // Page A — Welcome

    private void buildWelcomePage() {
        welcomePage = Ui.column(activity, 0);

        // The desktop's welcome page is the declarative loginscreen.xml —
        // layout, copy and entrances from the file, the two interactive
        // pills (and the MS logo) supplied as slots. The hand-built page
        // stays as the fallback (the desktop's unwrap_or_default rule).
        XmlScreen screen = XmlScreen.parse(activity, R.raw.loginscreen);
        if (screen != null) {
            android.widget.ImageView logo = new android.widget.ImageView(activity);
            logo.setImageResource(R.drawable.ic_microsoft);
            logo.setScaleType(android.widget.ImageView.ScaleType.FIT_CENTER);
            logo.setContentDescription("Microsoft");
            int logoSize = Ui.dp(activity, 40);
            LinearLayout.LayoutParams logoLp = new LinearLayout.LayoutParams(
                    logoSize, logoSize);
            logo.setLayoutParams(logoLp);

            TextView signIn = ModeSelectView.pillButton(activity, "Sign in with Microsoft",
                    FolaTheme.MS_PURPLE_CTA, Color.WHITE, Ui.R_ROW);
            signIn.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    showMsPage();
                }
            });

            TextView notNow = ModeSelectView.pillButton(activity, "Not now",
                    Color.TRANSPARENT, theme.primary, 0);
            notNow.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    listener.onNotNow();
                }
            });

            screen.slot("ms-logo", logo);
            screen.slot("microsoft-button", signIn);
            screen.slot("skip-button", notNow);
            View rendered = screen.render(activity);
            welcomePage.addView(rendered, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT));
        } else {
            buildWelcomePageFallback();
        }

        // Continue-as appears when a session already exists (data from the
        // shared account store; the same gating the desktop applies). It
        // rides under the declarative content with its own breathing room.
        continueAs = ModeSelectView.pillButton(activity, "Continue",
                theme.surfaceHighest, theme.onBackground, Ui.R_ROW);
        continueAs.setVisibility(View.GONE);
        continueAs.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                listener.onSignInFinished();
            }
        });
        LinearLayout.LayoutParams continueLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52));
        Ui.margins(continueLp, activity, 0, 16, 0, 0);
        welcomePage.addView(continueAs, continueLp);
    }

    /** The hand-built welcome page (the XML fallback). */
    private void buildWelcomePageFallback() {
        // The Microsoft mark, from res/drawable/ic_microsoft.xml — the
        // real four-square logo (correct proportions and gap) rather than
        // four loose squares laid out by hand.
        android.widget.ImageView logo = new android.widget.ImageView(activity);
        logo.setImageResource(R.drawable.ic_microsoft);
        logo.setScaleType(android.widget.ImageView.ScaleType.FIT_CENTER);
        logo.setContentDescription("Microsoft");
        int logoSize = Ui.dp(activity, 48);
        LinearLayout.LayoutParams logoLp = new LinearLayout.LayoutParams(logoSize, logoSize);
        Ui.margins(logoLp, activity, 0, 8, 0, 24);
        welcomePage.addView(logo, logoLp);

        TextView title = Ui.text(activity, "Welcome to FolaMC", 28, theme.onBackground, true);
        welcomePage.addView(title);

        TextView body = Ui.text(activity,
                "Sign in with your Microsoft account to play Minecraft: Java Edition.",
                15, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams bodyLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(bodyLp, activity, 0, 6, 0, 24);
        body.setLineSpacing(Ui.dp(activity, 2), 1f);
        welcomePage.addView(body, bodyLp);

        TextView signIn = ModeSelectView.pillButton(activity, "Sign in with Microsoft",
                FolaTheme.MS_PURPLE_CTA, Color.WHITE, Ui.R_ROW);
        signIn.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showMsPage();
            }
        });
        LinearLayout.LayoutParams signInLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52));
        Ui.margins(signInLp, activity, 0, 0, 0, 8);
        welcomePage.addView(signIn, signInLp);

        TextView notNow = ModeSelectView.pillButton(activity, "Not now",
                Color.TRANSPARENT, theme.primary, 0);
        notNow.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                listener.onNotNow();
            }
        });
        LinearLayout.LayoutParams notNowLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(notNowLp, activity, 0, 4, 0, 0);
        welcomePage.addView(notNow, notNowLp);
    }

    private void refreshIdentity() {
        FolaApp app = FolaApp.get();
        app.loadAccounts(new FolaApp.Ui<Boolean>() {
            @Override
            public void onUi(Boolean ok) {
                JSONObject accounts = FolaApp.get().accounts();
                String username = accounts.optString("username", "");
                // A JSON null serializes to the literal string "null" on
                // some org.json builds — that is no session, it must not
                // read as "Continue as null".
                if (username == null || username.trim().isEmpty()
                        || "null".equalsIgnoreCase(username.trim())) {
                    return;
                }
                TextView target = continueAs;
                if (target == null) {
                    return;
                }
                target.setText("Continue as " + username);
                target.setVisibility(View.VISIBLE);
            }
        });
    }

    // ----------------------------------------------------------------
    // Page B — the Microsoft device code

    private void buildMsPage() {
        msPage = Ui.column(activity, 0);

        TextView title = Ui.text(activity, "Sign in with Microsoft", 22, theme.onBackground, true);
        msPage.addView(title);

        TextView intro = Ui.text(activity,
                "Enter the code on another device to sign in. This uses the same "
                        + "device sign-in flow as the desktop launcher.",
                14, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams introLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(introLp, activity, 0, 6, 0, 16);
        intro.setLineSpacing(Ui.dp(activity, 2), 1f);
        msPage.addView(intro, introLp);

        // The purple code card (desktop: rgba(5B5FC7, 0.16) on white —
        // here the dark-mode tint of the same family).
        LinearLayout codeCard = Ui.column(activity, 0);
        codeCard.setBackground(Ui.rounded(activity, 0x295B5FC7, 16));
        int cpad = Ui.dp(activity, 16);
        codeCard.setPadding(cpad, cpad, cpad, cpad);

        TextView cardLabel = Ui.text(activity,
                "Open microsoft.com/link and enter this code:",
                13, theme.onSurfaceVariant, false);
        codeCard.addView(cardLabel);

        msCode = Ui.text(activity, "—", 24, FolaTheme.MS_PURPLE_LIGHT, true);
        msCode.setGravity(Gravity.CENTER_HORIZONTAL);
        msCode.setLetterSpacing(0.12f);
        LinearLayout.LayoutParams codeLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(codeLp, activity, 0, 6, 0, 6);
        codeCard.addView(msCode, codeLp);

        msStatus = Ui.text(activity,
                "Press \u201CStart sign-in\u201D to get a code.", 13, theme.onSurfaceFaint, false);
        msStatus.setGravity(Gravity.CENTER_HORIZONTAL);
        codeCard.addView(msStatus);

        msPage.addView(codeCard, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        TextView start = ModeSelectView.pillButton(activity, "Start sign-in",
                FolaTheme.MS_PURPLE_CTA, Color.WHITE, Ui.R_ROW);
        LinearLayout.LayoutParams startLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52));
        Ui.margins(startLp, activity, 0, 16, 0, 8);
        msPage.addView(start, startLp);
        start.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                startDeviceSignIn();
            }
        });

        TextView back = ModeSelectView.pillButton(activity, "Back",
                Color.TRANSPARENT, theme.primary, 0);
        back.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                stopPolling();
                welcomePage.setVisibility(View.VISIBLE);
                msPage.setVisibility(View.GONE);
            }
        });
        msPage.addView(back, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    /** Page A <-> B swap with the expressive cross-fade. */
    private void showMsPage() {
        welcomePage.setVisibility(View.GONE);
        msPage.setVisibility(View.VISIBLE);
        Motion.riseIn(msPage, 0);
    }

    private void startDeviceSignIn() {
        final TextView status = msStatus;
        final TextView codeView = msCode;
        status.setText("Requesting a code\u2026");
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() {
                return Launcher.authStartDeviceCode();
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                if (raw == null) {
                    status.setText("Could not reach Microsoft — try again.");
                    return;
                }
                try {
                    JSONObject res = new JSONObject(raw);
                    if (res.has("error")) {
                        status.setText(res.optString("error"));
                        return;
                    }
                    String userCode = res.optString("user_code", "");
                    deviceCode = userCode;
                    pollIntervalSec = Math.max(3, res.optInt("interval", 5));
                    msCode.setText(userCode);
                    status.setText("Waiting for you to finish\u2026");
                    startPolling();
                } catch (Exception e) {
                    status.setText("Bad response from the sign-in service.");
                }
            }
        });
    }

    private void startPolling() {
        stopPolling();
        polling = true;
        main.postDelayed(pollTick, pollIntervalSec * 1000L);
    }

    private void stopPolling() {
        polling = false;
        main.removeCallbacks(pollTick);
    }

    private void pollOnce() {
        if (!polling) {
            return;
        }
        final String code = deviceCode;
        if (code == null || code.isEmpty()) {
            return;
        }
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() {
                return Launcher.authPollDeviceCode(code);
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                if (!polling || raw == null) {
                    return;
                }
                try {
                    JSONObject res = new JSONObject(raw);
                    String state = res.optString("state", "error");
                    if ("pending".equals(state)) {
                        main.postDelayed(pollTick, pollIntervalSec * 1000L);
                    } else if ("signed_in".equals(state)) {
                        stopPolling();
                        FolaApp.get().loadAccounts(null);
                        listener.onSignInFinished();
                    } else {
                        stopPolling();
                        msStatus.setText(res.optString("message", "Sign-in failed."));
                    }
                } catch (Exception e) {
                    stopPolling();
                }
            }
        });
    }

    @Override
    protected void onDetachedFromWindow() {
        stopPolling();
        super.onDetachedFromWindow();
    }
}
