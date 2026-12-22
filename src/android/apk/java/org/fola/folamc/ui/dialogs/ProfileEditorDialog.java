package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.Ui;
import org.json.JSONObject;

/**
 * The visual launch-profile editor — the Android body of the desktop's
 * "Customise instance" dialog. Every field IS a key of
 * {@code <instancename>.json}: NAME, ICON (the four launcher presets or
 * a custom file path), CLIENT_JAR_FILE, INDEX, LWJGL, LOG and the
 * MODLOADER + MODLOADER_VERSION pair. Save writes the profile and
 * mirrors NAME + ICON + MODLOADER into instance.json, so the tile, the
 * header and the prepare flows follow (the bridge does exactly what the
 * desktop's submit_profile_editor does).
 */
public final class ProfileEditorDialog extends Dialog implements Dialogs.Now {

    /** Called after a successful save (the caller refreshes its views). */
    public interface Saved {
        void onSaved();
    }

    private static final String[] LOADERS = {"Vanilla", "Fabric", "Quilt", "NeoForge", "Forge"};

    private final Activity activity;
    private final String rel;
    private final Saved saved;

    private JSONObject profile;
    private String icon = "launcher:1";
    private String loader = "Vanilla";

    private LinearLayout iconPresets;
    private EditText nameInput;
    private EditText jarInput;
    private EditText indexInput;
    private EditText lwjglInput;
    private EditText logInput;
    private EditText loaderVersionInput;
    private TextView loaderValue;
    private TextView errorLine;
    private TextView saveButton;
    private LinearLayout busyLine;

    public ProfileEditorDialog(Activity activity, String rel, Saved saved) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.rel = rel;
        this.saved = saved;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
        load();
    }

    // ----------------------------------------------------------------
    // The frame

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout root = Ui.column(activity, theme.background);

        root.addView(Ui.text(activity, "Customise instance", 20, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        root.addView(Ui.text(activity,
                "Every field is a key of " + rel.substring(rel.lastIndexOf('/') + 1)
                        + ".json \u2014 the launch profile this instance runs on.",
                13, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout fields = Ui.column(activity, 0);
        LinearLayout.LayoutParams fieldsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(fieldsLp, activity, 0, 14, 0, 0);
        root.addView(fields, fieldsLp);

        // ── ICON ────────────────────────────────────────────────────────────
        fields.addView(fieldBlock("ICON", "How the instance shows in lists"));
        iconPresets = Ui.row(activity, 0);
        paintIconPresets();
        LinearLayout.LayoutParams presetsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(presetsLp, activity, 0, 8, 0, 0);
        fields.addView(iconPresets, presetsLp);
        final EditText iconPath = input("A png / svg / ico path (launcher:1 \u2013 launcher:4 picks a preset)");
        iconPath.setOnFocusChangeListener(new View.OnFocusChangeListener() {
            @Override
            public void onFocusChange(View v, boolean hasFocus) {
                if (!hasFocus) {
                    icon = iconPath.getText().toString().trim();
                    if (icon.isEmpty()) {
                        icon = "launcher:1";
                    }
                    paintIconPresets();
                }
            }
        });
        fields.addView(iconPath, fieldLp());

        // ── NAME ────────────────────────────────────────────────────────────
        fields.addView(fieldBlock("NAME", "The instance's display name"));
        nameInput = input("Instance name");
        fields.addView(nameInput, fieldLp());

        // ── MODLOADER ───────────────────────────────────────────────────────
        fields.addView(fieldBlock("MODLOADER",
                "The loader jar + libraries live under LWJGL, Maven-style"));
        LinearLayout loaderRow = Ui.row(activity, 0);
        loaderValue = Ui.text(activity, "Vanilla", 14, theme.primary, true);
        loaderValue.setBackground(Ui.ripple(activity, theme.surfaceHighest, Ui.R_CHIP));
        loaderValue.setPadding(Ui.dp(activity, 12), Ui.dp(activity, 8),
                Ui.dp(activity, 12), Ui.dp(activity, 8));
        loaderValue.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showLoaderMenu(loaderValue);
            }
        });
        loaderRow.addView(loaderValue, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        loaderVersionInput = input("MODLOADER_VERSION (empty for Vanilla)");
        LinearLayout.LayoutParams lvLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        lvLp.leftMargin = Ui.dp(activity, 8);
        loaderRow.addView(loaderVersionInput, lvLp);
        fields.addView(loaderRow, fieldLp());

        // ── the path fields ────────────────────────────────────────────────
        fields.addView(fieldBlock("CLIENT_JAR_FILE", "The version's client jar to launch"));
        jarInput = input("path to the client jar");
        fields.addView(jarInput, fieldLp());

        fields.addView(fieldBlock("INDEX", "The asset index the game runs with"));
        indexInput = input("path to the index json");
        fields.addView(indexInput, fieldLp());

        fields.addView(fieldBlock("LWJGL", "The libraries root (LWJGL + loader jars)"));
        lwjglInput = input("path to the libraries folder");
        fields.addView(lwjglInput, fieldLp());

        fields.addView(fieldBlock("LOG", "Where the game's logs go"));
        logInput = input("path to the logs folder");
        fields.addView(logInput, fieldLp());

        // ── status + actions ────────────────────────────────────────────────
        errorLine = Ui.text(activity, "", 12, theme.error, false);
        errorLine.setVisibility(View.GONE);
        fields.addView(errorLine, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        busyLine = Ui.row(activity, 0);
        busyLine.addView(Ui.text(activity, "Saving\u2026", 13,
                theme.onSurfaceVariant, false), new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        busyLine.setVisibility(View.GONE);
        fields.addView(busyLine, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout actions = Ui.row(activity, 0);
        LinearLayout.LayoutParams actionsLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(actionsLp, activity, 0, 18, 0, 0);
        actions.setGravity(Gravity.RIGHT);
        TextView cancel = Dialogs.pill(activity, "Cancel",
                theme.surfaceHighest, theme.onSurfaceVariant, 20);
        cancel.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                Dialogs.close(ProfileEditorDialog.this);
            }
        });
        actions.addView(cancel, new LinearLayout.LayoutParams(
                Ui.dp(activity, 108), Ui.dp(activity, 46)));
        saveButton = Dialogs.pill(activity, "Save",
                theme.primary, theme.onPrimary, 20);
        LinearLayout.LayoutParams saveLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 108), Ui.dp(activity, 46));
        saveLp.leftMargin = Ui.dp(activity, 10);
        actions.addView(saveButton, saveLp);
        saveButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                save();
            }
        });
        fields.addView(actions, actionsLp);

        ScrollView scroll = new ScrollView(activity);
        scroll.addView(root, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        setContentView(scroll);
        Dialogs.frame(this, root, activity, 460);
    }

    /** A field label + its one-line explanation, stacked as one block. */
    private LinearLayout fieldBlock(String label, String hint) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout column = Ui.column(activity, 0);
        column.addView(Ui.text(activity, label, 13, theme.onBackground, true), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        column.addView(Ui.text(activity, hint, 11, theme.onSurfaceFaint, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return column;
    }

    private EditText input(String hint) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        EditText field = new EditText(activity);
        field.setHint(hint);
        field.setTextSize(13);
        field.setTextColor(theme.onBackground);
        field.setHintTextColor(theme.onSurfaceFaint);
        field.setBackground(Ui.outlinedField(activity, theme.surface,
                theme.outlineVariant, 14));
        int pad = Ui.dp(activity, 12);
        field.setPadding(pad, Ui.dp(activity, 10), pad, Ui.dp(activity, 10));
        field.setSingleLine(true);
        return field;
    }

    private LinearLayout.LayoutParams fieldLp() {
        LinearLayout.LayoutParams lp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(lp, activity, 0, 8, 0, 14);
        return lp;
    }

    /** The four launcher presets (launcher:1 .. launcher:4). */
    private void paintIconPresets() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        iconPresets.removeAllViews();
        int[] colors = {0xFF6750A4, 0xFF386A20, 0xFF006A6A, 0xFF8E2500};
        int[] symbols = {R.drawable.ic_deployed_code, R.drawable.ic_minecraft_logo,
                R.drawable.ic_extension, R.drawable.ic_local_fire_department};
        for (int i = 0; i < 4; i++) {
            final int index = i;
            android.widget.FrameLayout tile = new android.widget.FrameLayout(activity);
            boolean active = icon.equals("launcher:" + (i + 1));
            android.graphics.drawable.GradientDrawable bg =
                    Ui.rounded(activity, colors[i], 16);
            if (active) {
                // The active preset wears the theme ring.
                bg.setStroke(Ui.dp(activity, 3), theme.primary);
            }
            tile.setBackground(bg);
            android.widget.ImageView symbol = new android.widget.ImageView(activity);
            symbol.setImageResource(symbols[i]);
            symbol.setColorFilter(0xFFFFFFFF);
            tile.addView(symbol, new android.widget.FrameLayout.LayoutParams(
                    Ui.dp(activity, 20), Ui.dp(activity, 20), Gravity.CENTER));
            tile.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    icon = "launcher:" + (index + 1);
                    paintIconPresets();
                }
            });
            LinearLayout.LayoutParams tileLp = new LinearLayout.LayoutParams(
                    Ui.dp(activity, 44), Ui.dp(activity, 44));
            if (i > 0) {
                tileLp.leftMargin = Ui.dp(activity, 10);
            }
            iconPresets.addView(tile, tileLp);
        }
    }

    private void showLoaderMenu(View anchor) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout menu = Ui.column(activity, 0);
        menu.setBackground(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        int pad = Ui.dp(activity, 6);
        menu.setPadding(pad, pad, pad, pad);
        for (int i = 0; i < LOADERS.length; i++) {
            final String option = LOADERS[i];
            LinearLayout row = Ui.row(activity, 0);
            row.setPadding(Ui.dp(activity, 12), Ui.dp(activity, 10),
                    Ui.dp(activity, 12), Ui.dp(activity, 10));
            row.setBackground(Ui.ripple(activity, theme.surfaceHigh, Ui.R_ROW));
            row.addView(Ui.text(activity, option, 14,
                    option.equals(loader) ? theme.primary : theme.onBackground,
                    option.equals(loader)));
            row.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    loader = option;
                    loaderValue.setText(loader);
                    loaderVersionInput.setVisibility(
                            "Vanilla".equals(loader) ? View.GONE : View.VISIBLE);
                }
            });
            menu.addView(row, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
        android.widget.PopupWindow popup = new android.widget.PopupWindow(menu,
                Ui.dp(activity, 220), ViewGroup.LayoutParams.WRAP_CONTENT, true);
        popup.setBackgroundDrawable(Ui.rounded(activity, theme.surfaceHigh, Ui.R_CARD));
        popup.setOutsideTouchable(true);
        popup.showAsDropDown(anchor, 0, Ui.dp(activity, 4));
        Motion.springIn(menu);
    }

    // ----------------------------------------------------------------
    // Load + save

    private void load() {
        busyLine.setVisibility(View.VISIBLE);
        FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
            @Override
            public JSONObject run() throws Exception {
                return new JSONObject(Launcher.profileGet(rel));
            }
        }, new FolaApp.Ui<JSONObject>() {
            @Override
            public void onUi(JSONObject result) {
                busyLine.setVisibility(View.GONE);
                if (result == null || result.has("error")) {
                    fail(result == null ? "Could not read the profile."
                            : result.optString("error"));
                    return;
                }
                profile = result.optJSONObject("profile");
                if (profile == null) {
                    fail("Could not read the profile.");
                    return;
                }
                icon = profile.optString("ICON", "launcher:1");
                nameInput.setText(profile.optString("NAME", ""));
                jarInput.setText(profile.optString("CLIENT_JAR_FILE", ""));
                indexInput.setText(profile.optString("INDEX", ""));
                lwjglInput.setText(profile.optString("LWJGL", ""));
                logInput.setText(profile.optString("LOG", ""));
                loader = result.optString("loader", "Vanilla");
                loaderValue.setText(loader);
                String loaderVersion = result.optString("loader_version", "");
                loaderVersionInput.setText("Stable".equals(loaderVersion) ? "" : loaderVersion);
                loaderVersionInput.setVisibility(
                        "Vanilla".equals(loader) ? View.GONE : View.VISIBLE);
                paintIconPresets();
            }
        });
    }

    private void save() {
        if (profile == null) {
            return;
        }
        errorLine.setVisibility(View.GONE);
        try {
            JSONObject edited = new JSONObject(profile.toString());
            edited.put("ICON", icon);
            edited.put("NAME", nameInput.getText().toString().trim());
            edited.put("CLIENT_JAR_FILE", jarInput.getText().toString().trim());
            edited.put("INDEX", indexInput.getText().toString().trim());
            edited.put("LWJGL", lwjglInput.getText().toString().trim());
            edited.put("LOG", logInput.getText().toString().trim());
            if (loader.isEmpty() || "Vanilla".equals(loader)) {
                edited.put("MODLOADER", JSONObject.NULL);
                edited.put("MODLOADER_VERSION", JSONObject.NULL);
            } else {
                edited.put("MODLOADER", loader);
                edited.put("MODLOADER_VERSION",
                        loaderVersionInput.getText().toString().trim());
            }
            busyLine.setVisibility(View.VISIBLE);
            final String payload = edited.toString();
            FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                @Override
                public String run() throws Exception {
                    return Launcher.profileSave(rel, payload);
                }
            }, new FolaApp.Ui<String>() {
                @Override
                public void onUi(String raw) {
                    busyLine.setVisibility(View.GONE);
                    try {
                        JSONObject parsed = raw == null
                                ? new JSONObject() : new JSONObject(raw);
                        if (parsed.optBoolean("ok")) {
                            Dialogs.close(ProfileEditorDialog.this);
                            if (saved != null) {
                                saved.onSaved();
                            }
                        } else {
                            fail(parsed.optString("error", "Could not save the profile."));
                        }
                    } catch (Exception e) {
                        fail("Could not save the profile.");
                    }
                }
            });
        } catch (Exception e) {
            fail("Could not save the profile.");
        }
    }

    private void fail(String message) {
        errorLine.setText(message);
        errorLine.setVisibility(View.VISIBLE);
    }

    @Override
    public void dismissNow() {
        super.dismiss();
    }
}
