package org.fola.folamc.ui;

import android.app.Activity;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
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
        // The desktop's tonal wash: the page is a 50/50 blend of SURFACE
        // and SURFACE_CONTAINER_LOW, so the card visibly floats above it
        // instead of sinking into a same-black page (the "black box"
        // fix the desktop login carries).
        setBackgroundColor(FolaTheme.blend(theme.background, theme.surfaceLow, 0.5f));
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        FrameLayout wrapper = new FrameLayout(activity);
        wrapper.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        card = Ui.column(activity, 0);
        // The desktop card: SURFACE_CONTAINER_HIGH fill, a 1px
        // OUTLINE_VARIANT border and a 24px radius, so the silhouette
        // stays readable on every theme.
        android.graphics.drawable.GradientDrawable cardBg =
                Ui.rounded(activity, theme.surfaceHigh, 24);
        cardBg.setStroke(Ui.dp(activity, 1), theme.outlineVariant);
        card.setBackground(cardBg);
        int pad = Ui.dp(activity, profile.useNavigationRail() ? 32 : 24);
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
        // The desktop paints M3 Expressive shapes in Microsoft purple
        // BEHIND the card's content (low alpha, non-interactive). The
        // pages ride a frame over the same canvas so the deco shows
        // through on both.
        FrameLayout cardContent = new FrameLayout(activity);
        cardContent.addView(new ShapeDeco(activity), new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        cardContent.addView(welcomePage, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        msPage.setVisibility(View.GONE);
        cardContent.addView(msPage, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        card.addView(cardContent, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        addView(wrapper, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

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

            View signIn = msSignInButton();

            TextView notNow = ModeSelectView.pillButton(activity, "Not now",
                    Color.TRANSPARENT, FolaTheme.MS_PURPLE_LIGHT, 0);
            Ui.size(notNow, 14);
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
    }

    /**
     * The desktop's MS pill: a 52-high fully-rounded filled button in
     * Microsoft purple with the four-square mark and the label side by
     * side (the desktop's m3_pill content row, gap 10).
     */
    private View msSignInButton() {
        LinearLayout button = Ui.row(activity, 0);
        button.setGravity(Gravity.CENTER);

        ImageView mark = new ImageView(activity);
        mark.setImageResource(R.drawable.ic_microsoft);
        mark.setScaleType(ImageView.ScaleType.FIT_CENTER);
        button.addView(mark, new LinearLayout.LayoutParams(
                Ui.dp(activity, 17), Ui.dp(activity, 17)));

        TextView label = Ui.text(activity, "Sign in with Microsoft",
                15, Color.WHITE, true);
        LinearLayout.LayoutParams labelLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        labelLp.leftMargin = Ui.dp(activity, 10);
        button.addView(label, labelLp);

        button.setBackground(Ui.ripple(activity, FolaTheme.MS_PURPLE_CTA, 26));
        Motion.press(button);
        // The desktop pill is 52 high and stretches the actions column's
        // width; the slot honors a view that brings its own params.
        button.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 52)));
        button.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showMsPage();
            }
        });
        return button;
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
                Color.TRANSPARENT, FolaTheme.MS_PURPLE_LIGHT, 0);
        Ui.size(notNow, 14);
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

    /**
     * The desktop's login_shape_deco: a 12-sided M3 Expressive cookie in
     * the card's top-right corner and a four-leaf clover in the
     * bottom-left, both Microsoft purple at the desktop's low alphas
     * (0x7A5AF8 at 16%, 0xCFC6FF at 12%), painted behind the content and
     * never interactive. Each shape is stamped OPAQUE into its own little
     * bitmap (a union of circles, so translucent overlaps never seam) and
     * then drawn once with the alpha — one flat tint per shape.
     */
    private static final class ShapeDeco extends View {

        private final android.graphics.Bitmap cookie;
        private final android.graphics.Bitmap clover;

        ShapeDeco(Context context) {
            super(context);
            // A plain View skips onDraw by default; this one paints.
            setWillNotDraw(false);
            setClickable(false);
            setFocusable(false);
            cookie = stamp(12, 0.35f, 0.14f, 1.0f, 0xFF7A5AF8);
            clover = stamp(4, 0.25f, 0.163f, 0.55f, 0xFFCFC6FF);
        }

        /**
         * One opaque union-of-circles badge: {@code n} lobes of radius
         * {@code lobe} (relative to the full square) with centers on a
         * ring of radius {@code ring}, over a center circle of radius
         * {@code ring * centerFill}, stamped in {@code color} inside a
         * 160 px square. The stamp is opaque so overlapping circles never
         * seam; the caller draws it translucent in one flat pass.
         */
        private android.graphics.Bitmap stamp(int n, float ring, float lobe,
                float centerFill, int color) {
            int size = 160;
            android.graphics.Bitmap bitmap = android.graphics.Bitmap.createBitmap(
                    size, size, android.graphics.Bitmap.Config.ARGB_8888);
            Canvas canvas = new Canvas(bitmap);
            Paint opaque = new Paint(Paint.ANTI_ALIAS_FLAG);
            opaque.setColor(color);
            float c = size / 2f;
            float ringPx = c * ring * 2f;
            float lobePx = c * lobe * 2f;
            canvas.drawCircle(c, c, ringPx * centerFill, opaque);
            for (int i = 0; i < n; i++) {
                // A clover's four leaves sit on the diagonals.
                double angle = (Math.PI * 2 * i) / n - (n == 4 ? Math.PI / 4 : 0);
                canvas.drawCircle(
                        c + (float) Math.cos(angle) * ringPx,
                        c + (float) Math.sin(angle) * ringPx,
                        lobePx, opaque);
            }
            return bitmap;
        }

        @Override
        protected void onDraw(Canvas canvas) {
            super.onDraw(canvas);
            int w = getWidth();
            int h = getHeight();
            if (w <= 0 || h <= 0) {
                return;
            }
            // Cookie, top-right: 92 dp wide, 46 dp in from the right edge
            // and 40 dp down from the top, turned 18° (the desktop's
            // frame at rest).
            int cookieSize = Ui.dp(getContext(), 92);
            Paint cookiePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
            cookiePaint.setAlpha(41); // 16%
            canvas.save();
            canvas.rotate(18f, w - Ui.dp(getContext(), 46), Ui.dp(getContext(), 40 + 46));
            canvas.drawBitmap(cookie, null, new android.graphics.RectF(
                    w - Ui.dp(getContext(), 46) - cookieSize / 2f,
                    Ui.dp(getContext(), 40 + 46) - cookieSize / 2f,
                    w - Ui.dp(getContext(), 46) + cookieSize / 2f,
                    Ui.dp(getContext(), 40 + 46) + cookieSize / 2f), cookiePaint);
            canvas.restore();

            // Clover, bottom-left: 72 dp wide, 34 dp in from the left
            // edge and 30 dp up from the bottom, turned -12°.
            int cloverSize = Ui.dp(getContext(), 72);
            Paint cloverPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
            cloverPaint.setAlpha(31); // 12%
            canvas.save();
            canvas.rotate(-12f, Ui.dp(getContext(), 34), h - Ui.dp(getContext(), 30 + 36));
            canvas.drawBitmap(clover, null, new android.graphics.RectF(
                    Ui.dp(getContext(), 34) - cloverSize / 2f,
                    h - Ui.dp(getContext(), 30 + 36) - cloverSize / 2f,
                    Ui.dp(getContext(), 34) + cloverSize / 2f,
                    h - Ui.dp(getContext(), 30 + 36) + cloverSize / 2f), cloverPaint);
            canvas.restore();
        }
    }
}
