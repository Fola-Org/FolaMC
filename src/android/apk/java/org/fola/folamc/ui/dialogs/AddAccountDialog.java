package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.graphics.Color;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.MainView;
import org.fola.folamc.ui.Ui;
import org.json.JSONObject;

/**
 * The add-account dialog - the desktop's three methods: the Microsoft
 * device-code flow (code card + polling), the Ely.By form, and the
 * premium-gated offline profile.
 */
public final class AddAccountDialog extends Dialog implements Dialogs.Now {

    public static final String METHOD_MICROSOFT = "microsoft";
    public static final String METHOD_ELYBY = "elyby";
    public static final String METHOD_OFFLINE = "offline";

    private final Activity activity;
    private final MainView shell;
    private final String method;
    private final Handler main = new Handler(Looper.getMainLooper());

    private LinearLayout body;
    private TextView msStatus;
    private TextView msCode;
    private EditText elyUser;
    private EditText elyPass;
    private EditText elyOtp;
    private EditText offlineName;
    private String deviceCode;
    private int pollIntervalSec = 5;
    private boolean polling;
    private final Runnable pollTick = new Runnable() {
        @Override
        public void run() {
            pollOnce();
        }
    };

    public AddAccountDialog(Activity activity, MainView shell, String method) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.shell = shell;
        this.method = method;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout root = Ui.column(activity, theme.background);
        int hpad = Ui.dp(activity, 22);
        root.setPadding(hpad, Ui.dp(activity, 20), hpad, Ui.dp(activity, 20));
        root.addView(Ui.text(activity, "Add an account", 20, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        body = Ui.column(activity, 0);
        LinearLayout.LayoutParams bodyLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(bodyLp, activity, 0, 14, 0, 0);
        root.addView(body, bodyLp);

        String label = METHOD_ELYBY.equals(method) ? "Ely.By account"
                : METHOD_OFFLINE.equals(method) ? "Offline profile" : "Microsoft account";
        root.addView(Ui.text(activity, label, 12, theme.onSurfaceFaint, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        if (METHOD_ELYBY.equals(method)) {
            buildElyBy(theme);
        } else if (METHOD_OFFLINE.equals(method)) {
            buildOffline(theme);
        } else {
            buildMicrosoft(theme);
        }
        if (msStatus == null) {
            // The Ely.By and offline variants report their errors into
            // their own line (only the Microsoft card used to have one, so
            // a failed sign-in there said nothing).
            msStatus = Ui.text(activity, "", 12, theme.error, false);
            msStatus.setVisibility(View.GONE);
            body.addView(msStatus, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        setContentView(Dialogs.card(activity, root));
        Dialogs.frame(this, root, activity, 480);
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

    private void buildMicrosoft(final FolaTheme.Spec theme) {
        body.addView(Ui.text(activity,
                "Enter the code on another device to sign in with Microsoft.",
                13, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout codeCard = Ui.column(activity, 0);
        codeCard.setBackground(Ui.rounded(activity, 0x295B5FC7, 16));
        int pad = Ui.dp(activity, 16);
        codeCard.setPadding(pad, pad, pad, pad);
        msCode = Ui.text(activity, "-", 22, FolaTheme.MS_PURPLE_LIGHT, true);
        msCode.setGravity(Gravity.CENTER_HORIZONTAL);
        msCode.setLetterSpacing(0.12f);
        codeCard.addView(msCode, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        msStatus = Ui.text(activity, "Press start to get a code.", 12, theme.onSurfaceVariant, false);
        msStatus.setGravity(Gravity.CENTER_HORIZONTAL);
        codeCard.addView(msStatus, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        LinearLayout.LayoutParams cardLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(cardLp, activity, 0, 10, 0, 0);
        body.addView(codeCard, cardLp);

        TextView start = Dialogs.pill(activity, "Start device sign-in",
                FolaTheme.MS_PURPLE_CTA, Color.WHITE, 20);
        body.addView(start, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 48)));
        start.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                startDeviceFlow();
            }
        });
    }

    private void startDeviceFlow() {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.authStartDeviceCode();
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                if (raw == null) {
                    msStatus.setText("Could not reach Microsoft.");
                    return;
                }
                try {
                    JSONObject res = new JSONObject(raw);
                    if (res.has("error")) {
                        msStatus.setText(res.optString("error"));
                        return;
                    }
                    deviceCode = res.optString("user_code", "");
                    pollIntervalSec = Math.max(3, res.optInt("interval", 5));
                    msCode.setText(deviceCode);
                    msStatus.setText("Waiting for you to finish...");
                    polling = true;
                    main.postDelayed(pollTick, pollIntervalSec * 1000L);
                } catch (Exception e) {
                    msStatus.setText("Bad response from the sign-in service.");
                }
            }
        });
    }

    private void pollOnce() {
        if (!polling || deviceCode == null) {
            return;
        }
        final String code = deviceCode;
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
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
                        polling = false;
                        shell.refreshAccounts();
                        dismiss();
                    } else {
                        polling = false;
                        msStatus.setText(res.optString("message", "Sign-in failed."));
                    }
                } catch (Exception e) {
                    polling = false;
                }
            }
        });
    }

    private void buildElyBy(final FolaTheme.Spec theme) {
        // The Microsoft gate, same rule as the desktop's locked notice:
        // Ely.By behaves like an offline profile (no online login) until a
        // Microsoft account is signed in.
        final boolean microsoft = FolaApp.get().accounts().optBoolean("microsoft", false);
        if (!microsoft) {
            LinearLayout lockCard = Ui.column(activity, 0);
            lockCard.setBackground(Ui.rounded(activity, theme.errorContainer, 16));
            int pad = Ui.dp(activity, 16);
            lockCard.setPadding(pad, pad, pad, pad);
            lockCard.addView(Ui.text(activity, "Ely.By sign-in is locked",
                    15, theme.onErrorContainer, true), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            lockCard.addView(Ui.text(activity,
                    "Ely.By behaves like an offline profile until a Microsoft account "
                            + "is signed in — add one first, then Ely.By unlocks here.",
                    12, theme.onErrorContainer, false), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            body.addView(lockCard, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return;
        }
        body.addView(fieldLabel("Ely.By username or email", theme));
        elyUser = field(theme);
        body.addView(elyUser, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        body.addView(fieldLabel("Ely.By password", theme));
        elyPass = field(theme);
        elyPass.setInputType(android.text.InputType.TYPE_CLASS_TEXT
                | android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD);
        body.addView(elyPass, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        body.addView(fieldLabel("Two-factor code (optional)", theme));
        elyOtp = field(theme);
        body.addView(elyOtp, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        TextView signIn = Dialogs.pill(activity, "Sign in with Ely.by",
                FolaTheme.MS_PURPLE_CTA, Color.WHITE, 20);
        LinearLayout.LayoutParams lp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 48));
        Ui.margins(lp, activity, 0, 12, 0, 0);
        body.addView(signIn, lp);
        signIn.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                submitElyBy();
            }
        });
    }

    private void submitElyBy() {
        final String user = elyUser.getText().toString().trim();
        final String pass = elyPass.getText().toString();
        final String otp = elyOtp.getText().toString().trim();
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.elybyLogin(user, pass, otp);
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                try {
                    JSONObject parsed = raw == null ? new JSONObject() : new JSONObject(raw);
                    if (parsed.optBoolean("ok")) {
                        shell.refreshAccounts();
                        dismiss();
                    } else {
                        msStatusLike(parsed.optString("error",
                                "Sign-in failed."));
                    }
                } catch (Exception e) {
                    msStatusLike("Sign-in failed.");
                }
            }
        });
    }

    private void buildOffline(final FolaTheme.Spec theme) {
        final boolean premium = FolaApp.get().accounts().optBoolean("premium", false);
        if (!premium) {
            LinearLayout lockCard = Ui.column(activity, 0);
            lockCard.setBackground(Ui.rounded(activity, theme.errorContainer, 16));
            int pad = Ui.dp(activity, 16);
            lockCard.setPadding(pad, pad, pad, pad);
            lockCard.addView(Ui.text(activity, "Offline profiles are locked",
                    15, theme.onErrorContainer, true), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            lockCard.addView(Ui.text(activity,
                    "Sign in with a Microsoft or Ely.By account first; "
                            + "offline mode unlocks after that.",
                    12, theme.onErrorContainer, false), Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            body.addView(lockCard, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return;
        }
        body.addView(fieldLabel("Player", theme));
        offlineName = field(theme);
        body.addView(offlineName, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        TextView create = Dialogs.pill(activity, "Create offline profile",
                FolaTheme.MS_PURPLE_CTA, Color.WHITE, 20);
        LinearLayout.LayoutParams lp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 48));
        Ui.margins(lp, activity, 0, 12, 0, 0);
        body.addView(create, lp);
        create.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                String name = offlineName.getText().toString().trim();
                if (name.isEmpty()) {
                    msStatusLike("Enter a username for the offline profile.");
                    return;
                }
                submitOffline(name);
            }
        });
    }

    private void submitOffline(final String name) {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.offlineProfile(name);
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                try {
                    JSONObject parsed = raw == null ? new JSONObject() : new JSONObject(raw);
                    if (parsed.optBoolean("ok")) {
                        shell.refreshAccounts();
                        dismiss();
                    } else {
                        msStatusLike(parsed.optString("error", "Could not create the profile."));
                    }
                } catch (Exception e) {
                    msStatusLike("Could not create the profile.");
                }
            }
        });
    }

    private TextView fieldLabel(String label, FolaTheme.Spec theme) {
        TextView view = Ui.text(activity, label, 12, theme.onSurfaceVariant, false);
        LinearLayout.LayoutParams lp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(lp, activity, 0, 10, 0, 4);
        view.setLayoutParams(lp);
        return view;
    }

    private EditText field(FolaTheme.Spec theme) {
        EditText field = new EditText(activity);
        Ui.size(field, 14);
        field.setTextColor(theme.onBackground);
        field.setHintTextColor(theme.onSurfaceFaint);
        field.setBackground(Ui.outlinedField(activity, theme.surface, theme.outlineVariant, 14));
        field.setPadding(Ui.dp(activity, 12), 0, Ui.dp(activity, 12), 0);
        field.setSingleLine(true);
        return field;
    }

    private void msStatusLike(String message) {
        if (msStatus != null) {
            msStatus.setText(message);
            msStatus.setVisibility(View.VISIBLE);
        }
    }

    @Override
    protected void onStop() {
        polling = false;
        main.removeCallbacks(pollTick);
        super.onStop();
    }
}
