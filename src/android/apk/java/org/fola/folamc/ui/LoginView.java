package org.fola.folamc.ui;

import android.app.Activity;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.json.JSONObject;

/**
 * The Login screen — the Android voice of the desktop's login card, on
 * the M3 baseline treatment the desktop's "black box" fix arrived at:
 *
 * <ul>
 *   <li>the page behind the card is a soft tonal wash (surface toward
 *       surface-container) so the card visibly floats instead of
 *       sinking into a same-black page;</li>
 *   <li>the card is an elevated surface-container with a 1dp
 *       outline-variant border — its silhouette stays readable on
 *       every theme, light or dark;</li>
 *   <li>the Microsoft-purple M3 Expressive shape deco (a 12-sided
 *       cookie top-right, a four-leaf clover bottom-left) is painted
 *       behind the content at the desktop's exact alphas;</li>
 *   <li>the CTAs are full-round M3 pills: the Microsoft CTA carries
 *       the four-square mark inside the button (52dp, the #5B5FC7
 *       identity), "Not now" is a quiet text pill.</li>
 * </ul>
 *
 * The device-code flow runs over the Launcher JNI bridge: start a code
 * on a worker, show it in the purple card, poll once per interval on
 * the UI clock. Sign-in state (session.json + Users/) is saved by the
 * same Rust code the desktop uses.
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
        // The tonal wash page — the desktop's lerp(SURFACE,
        // SURFACE_CONTAINER_LOW, 0.5): a gently graded field the card
        // floats on, never the same near-black slab as the card itself.
        setBackgroundColor(FolaTheme.mix(theme.background, theme.surface, 0.5f));
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        FrameLayout wrapper = new FrameLayout(activity);
        wrapper.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        card = Ui.column(activity, 0);
        // The framed, elevated card: surface-container-high (the
        // desktop's card color) + the 1dp outline-variant border.
        card.setBackground(Ui.strokedRounded(activity, theme.surfaceLow,
                theme.outlineVariant, 24));
        int pad = Ui.dp(activity, 32);
        card.setPadding(pad, pad, pad, pad);

        FrameLayout.LayoutParams cardLp = new FrameLayout.LayoutParams(
                activity.getResources() == null ? ViewGroup.LayoutParams.MATCH_PARENT
                        : Ui.dp(activity, profile.loginCardWidthDp()),
                ViewGroup.LayoutParams.WRAP_CONTENT);
        cardLp.gravity = Gravity.CENTER;
        wrapper.addView(card, cardLp);

        // The pages ride one FrameLayout over the M3E shape deco, so the
        // deco stretches behind whichever page is showing.
        FrameLayout contentFrame = new FrameLayout(activity);
        contentFrame.addView(new ShapeDecoView(activity), new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        card.addView(contentFrame, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        buildWelcomePage();
        buildMsPage();
        contentFrame.addView(welcomePage, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        msPage.setVisibility(View.GONE);
        contentFrame.addView(msPage, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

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
                : Ui.dp(activity, profile.loginCardWidthDp());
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
            int logoSize = Ui.dp(activity, 21);
            LinearLayout.LayoutParams logoLp = new LinearLayout.LayoutParams(
                    logoSize, logoSize);
            logo.setLayoutParams(logoLp);

            View signIn = msPill("Sign in with Microsoft", 17);
            signIn.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    showMsPage();
                }
            });

            TextView notNow = textPill("Not now", 44);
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
        // rides under the declarative content with its own breathing room —
        // an M3 tonal button (secondary container, full-round).
        continueAs = ModeSelectView.pillButton(activity, "Continue",
                theme.secondaryContainer, theme.onSecondaryContainer, 26);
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
        LinearLayout brand = Ui.row(activity);
        android.widget.ImageView logo = new android.widget.ImageView(activity);
        logo.setImageResource(R.drawable.ic_microsoft);
        logo.setScaleType(android.widget.ImageView.ScaleType.FIT_CENTER);
        logo.setContentDescription("Microsoft");
        int logoSize = Ui.dp(activity, 21);
        LinearLayout.LayoutParams logoLp = new LinearLayout.LayoutParams(
                logoSize, logoSize);
        brand.addView(logo, logoLp);
        TextView brandLabel = Ui.text(activity, "Microsoft account",
                14, FolaTheme.MS_PURPLE_LIGHT, true);
        LinearLayout.LayoutParams labelLp = Ui.linear(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        labelLp.leftMargin = Ui.dp(activity, 10);
        brand.addView(brandLabel, labelLp);
        welcomePage.addView(brand, Ui.linear(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        TextView title = Ui.text(activity, "Sign in to play", 28, theme.onBackground, true);
        LinearLayout.LayoutParams titleLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(titleLp, activity, 0, 16, 0, 0);
        welcomePage.addView(title, titleLp);

        TextView body = Ui.text(activity,
                "FolaMC needs a Microsoft account that owns Minecraft: Java Edition, like other launchers.",
                14, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams bodyLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(bodyLp, activity, 0, 8, 0, 8);
        body.setLineSpacing(Ui.dp(activity, 2), 1f);
        welcomePage.addView(body, bodyLp);

        TextView body2 = Ui.text(activity,
                "No Minecraft install needed: FolaMC downloads it from Mojang for your account.",
                14, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams body2Lp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(body2Lp, activity, 0, 0, 0, 24);
        body2.setLineSpacing(Ui.dp(activity, 2), 1f);
        welcomePage.addView(body2, body2Lp);

        View signIn = msPill("Sign in with Microsoft", 17);
        signIn.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showMsPage();
            }
        });
        welcomePage.addView(signIn, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52)));

        TextView notNow = textPill("Not now", 44);
        notNow.setGravity(Gravity.CENTER);
        notNow.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                listener.onNotNow();
            }
        });
        LinearLayout.LayoutParams notNowLp = Ui.linear(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44));
        notNowLp.gravity = Gravity.CENTER_HORIZONTAL;
        Ui.margins(notNowLp, activity, 0, 8, 0, 0);
        welcomePage.addView(notNow, notNowLp);
    }

    /**
     * The Microsoft CTA — a full-round M3 filled pill (52dp) with the
     * four-square mark riding inside the button next to the label, the
     * desktop's exact pill (logo {logoDp}dp + 10dp gap + 15sp bold).
     * The explicit 52dp layout params (not setMinimumHeight) keep the
     * pill's height wherever it lands — XML slot or hand-built page.
     */
    private View msPill(String label, int logoDp) {
        LinearLayout pill = Ui.row(activity);
        pill.setGravity(Gravity.CENTER);
        pill.setBackground(Ui.ripple(activity, FolaTheme.MS_PURPLE_CTA, 26));
        int hpad = Ui.dp(activity, 20);
        pill.setPadding(hpad, 0, hpad, 0);
        pill.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52)));

        ImageView logo = new ImageView(activity);
        logo.setImageResource(R.drawable.ic_microsoft);
        logo.setScaleType(ImageView.ScaleType.FIT_CENTER);
        LinearLayout.LayoutParams logoLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, logoDp), Ui.dp(activity, logoDp));
        logo.setLayoutParams(logoLp);
        pill.addView(logo, logoLp);

        TextView text = Ui.text(activity, label, 15, Color.WHITE, true);
        LinearLayout.LayoutParams textLp = Ui.linear(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        textLp.leftMargin = Ui.dp(activity, 10);
        pill.addView(text, textLp);

        Motion.press(pill);
        return pill;
    }

    /** The quiet text pill — full-round, the M3 purple-light ink, 44dp. */
    private TextView textPill(String label, int heightDp) {
        TextView pill = new TextView(activity);
        pill.setText(label);
        pill.setAllCaps(false);
        pill.setTextSize(14);
        pill.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
        pill.setTextColor(FolaTheme.MS_PURPLE_LIGHT);
        pill.setGravity(Gravity.CENTER);
        pill.setBackground(Ui.ripple(activity, Color.TRANSPARENT, heightDp / 2));
        pill.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, heightDp)));
        Motion.press(pill);
        return pill;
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

        TextView title = Ui.text(activity, "Sign in with Microsoft",
                24, theme.onBackground, true);
        msPage.addView(title);

        TextView intro = Ui.text(activity,
                "Enter the code on another device to sign in. This uses the same "
                        + "device sign-in flow as the desktop launcher.",
                14, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams introLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(introLp, activity, 0, 8, 0, 20);
        intro.setLineSpacing(Ui.dp(activity, 2), 1f);
        msPage.addView(intro, introLp);

        // The purple code card (desktop: rgba(5B5FC7, 0.16) on white —
        // here the dark-mode tint of the same family).
        LinearLayout codeCard = Ui.column(activity, 0);
        codeCard.setBackground(Ui.rounded(activity, 0x295B5FC7, 16));
        int cpad = Ui.dp(activity, 20);
        codeCard.setPadding(cpad, cpad, cpad, cpad);

        TextView cardLabel = Ui.text(activity,
                "Open microsoft.com/link and enter this code:",
                13, theme.onSurfaceVariant, false);
        cardLabel.setGravity(Gravity.CENTER_HORIZONTAL);
        codeCard.addView(cardLabel);

        msCode = Ui.text(activity, "—", 32, FolaTheme.MS_PURPLE_LIGHT, true);
        msCode.setGravity(Gravity.CENTER_HORIZONTAL);
        msCode.setLetterSpacing(0.15f);
        LinearLayout.LayoutParams codeLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(codeLp, activity, 0, 10, 0, 10);
        codeCard.addView(msCode, codeLp);

        msStatus = Ui.text(activity,
                "Press \u201CStart sign-in\u201D to get a code.", 13, theme.onSurfaceFaint, false);
        msStatus.setGravity(Gravity.CENTER_HORIZONTAL);
        codeCard.addView(msStatus);

        msPage.addView(codeCard, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        View start = msPill("Start sign-in", 17);
        start.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                startDeviceSignIn();
            }
        });
        LinearLayout.LayoutParams startLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52));
        Ui.margins(startLp, activity, 0, 20, 0, 8);
        msPage.addView(start, startLp);

        TextView back = textPill("Back", 44);
        back.setGravity(Gravity.CENTER);
        back.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                stopPolling();
                welcomePage.setVisibility(View.VISIBLE);
                msPage.setVisibility(View.GONE);
            }
        });
        LinearLayout.LayoutParams backLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 44));
        msPage.addView(back, backLp);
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

    // ----------------------------------------------------------------
    // The M3 Expressive shape deco

    /**
     * The desktop's login_shape_deco, redrawn for Android: a 12-sided
     * cookie rotated 18° at the card's top-right (#7A5AF8 at 16%) and a
     * four-leaf clover rotated -12° at the bottom-left (#CFC6FF at
     * 12%) — both low-alpha, non-interactive, painted behind content.
     */
    private static final class ShapeDecoView extends View {
        ShapeDecoView(android.content.Context c) {
            super(c);
            setClickable(false);
        }

        @Override
        protected void onDraw(Canvas canvas) {
            super.onDraw(canvas);
            int w = getWidth();
            int h = getHeight();
            if (w <= 0 || h <= 0) {
                return;
            }
            // Top-right cookie: center 46px in from the right edge, 40
            // down from the top, outer radius 92 — the desktop's frame.
            drawCookie(canvas, w - dp(46), dp(40), dp(92),
                    (float) Math.toRadians(18), 0x297A5AF8);
            // Bottom-left clover: 34 in from the left, 30 up from the
            // bottom, radius 72, rotated -12°.
            drawClover(canvas, dp(34), h - dp(30), dp(72),
                    (float) Math.toRadians(-12), 0x1FCFC6FF);
        }

        /** A scalloped 12-sided cookie: radius oscillating r..0.86r. */
        private void drawCookie(Canvas canvas, float cx, float cy, float r,
                                float rotation, int color) {
            Path path = new Path();
            int sides = 12;
            for (int i = 0; i <= sides * 6; i++) {
                double t = Math.PI * 2 * i / (sides * 6.0);
                double wobble = 1.0 - 0.14 * (1.0 - Math.cos(t * sides)) / 2.0;
                double x = cx + r * wobble * Math.cos(t + rotation);
                double y = cy + r * wobble * Math.sin(t + rotation);
                if (i == 0) {
                    path.moveTo((float) x, (float) y);
                } else {
                    path.lineTo((float) x, (float) y);
                }
            }
            path.close();
            Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
            paint.setColor(color);
            paint.setStyle(Paint.Style.FILL);
            canvas.drawPath(path, paint);
        }

        /** A four-leaf clover: four circles around a small core. */
        private void drawClover(Canvas canvas, float cx, float cy, float r,
                                float rotation, int color) {
            Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
            paint.setColor(color);
            paint.setStyle(Paint.Style.FILL);
            float leaf = r * 0.52f;
            float off = r * 0.42f;
            for (int i = 0; i < 4; i++) {
                double a = rotation + Math.PI / 2 * i;
                canvas.drawCircle(cx + off * (float) Math.cos(a),
                        cy + off * (float) Math.sin(a), leaf, paint);
            }
            canvas.drawCircle(cx, cy, leaf * 0.9f, paint);
        }

        private int dp(int d) {
            return (int) (d * 1.5f);
        }
    }
}
