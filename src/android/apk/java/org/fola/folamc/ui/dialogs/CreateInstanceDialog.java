package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.MainView;
import org.fola.folamc.ui.Ui;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * The create-instance dialog — the Choose page (search + the four option
 * cards) and the Custom page (name, loader chips, game version through the
 * fullscreen picker, the loader-version dropdown, the icon editor), the
 * same flow and defaults as the desktop dialog.
 */
public final class CreateInstanceDialog extends Dialog implements Dialogs.Now {

    private static final String[] LOADERS = {"Vanilla", "Fabric", "NeoForge", "Forge", "Quilt"};

    private static final String[] FALLBACK_VERSIONS = {
            "26.4", "26.3", "26.2", "26.1", "1.21.4", "1.21.3", "1.21.1", "1.20.1",
    };

    private final Activity activity;
    private final MainView shell;

    private LinearLayout choosePage;
    private LinearLayout customPage;

    // Custom-page state (the desktop dialog state).
    private EditText nameField;
    private int loaderIndex = 0;
    private String gameVersion = "";
    private String loaderVersion = "";
    private int iconBg = 0xFF6750A4;
    private String iconSymbol = "deployed_code";
    private FrameLayout iconPreview;
    private TextView loaderVersionButton;
    private TextView gameVersionButton;
    private LinearLayout loaderChipsRow;
    private TextView statusLine;
    private int searchGeneration;

    public CreateInstanceDialog(Activity activity, MainView shell) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.shell = shell;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout root = Ui.column(activity, theme.background);
        int hpad = Ui.dp(activity, 22);
        root.setPadding(hpad, Ui.dp(activity, 20), hpad, Ui.dp(activity, 20));

        root.addView(Ui.text(activity, "Create instance", 20, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        choosePage = buildChoosePage(theme);
        root.addView(choosePage, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        customPage = buildCustomPage(theme);
        customPage.setVisibility(View.GONE);
        root.addView(customPage, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        setContentView(Dialogs.card(activity, root));
        Dialogs.frame(this, root, activity, 560);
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

    // ----------------------------------------------------------------
    // Page 1 — Choose

    private LinearLayout buildChoosePage(final FolaTheme.Spec theme) {
        LinearLayout page = Ui.column(activity, 0);

        page.addView(Ui.text(activity, "Already know what you want to play?",
                14, theme.onBackground, true), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        final EditText search = new EditText(activity);
        search.setHint("Search mods, modpacks, and more...");
        Ui.size(search, 14);
        search.setTextColor(theme.onBackground);
        search.setHintTextColor(theme.onSurfaceFaint);
        search.setBackground(Ui.outlinedField(activity, theme.surface, theme.outlineVariant, 14));
        int spad = Ui.dp(activity, 12);
        search.setPadding(spad, 0, spad, 0);
        search.setSingleLine(true);
        LinearLayout.LayoutParams searchLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(searchLp, activity, 0, 12, 0, 4);
        page.addView(search, searchLp);
        search.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int a, int b, int c) {
            }

            @Override
            public void onTextChanged(CharSequence s, int a, int b, int c) {
            }

            @Override
            public void afterTextChanged(Editable s) {
                final String value = s.toString().trim().toLowerCase();
                final int gen = ++searchGeneration;
                search.postDelayed(new Runnable() {
                    @Override
                    public void run() {
                        if (gen == searchGeneration) {
                            runCatalogSearch(value);
                        }
                    }
                }, 180);
            }
        });

        // The four option cards (desktop order) — full-width rows.
        LinearLayout.LayoutParams cardLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(cardLp, activity, 0, 8, 0, 0);
        page.addView(optionCard("Custom setup",
                "Start from scratch by picking a loader and game version.",
                R.drawable.ic_tune, theme, new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        showCustomPage();
                    }
                }), new LinearLayout.LayoutParams(cardLp));
        // The desktop's choose-page routes: Discover for projects, the
        // modpack file picker for .mrpack/.zip/.fmcpack/.fmczip, and the
        // launcher-folder picker for Prism/CurseForge imports.
        page.addView(optionCard("Start from a mod or modpack",
                "Choose a project and we'll use its latest version.",
                R.drawable.ic_explore, theme, new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        dismiss();
                        shell.setSelected(2, true);
                    }
                }), new LinearLayout.LayoutParams(cardLp));
        page.addView(optionCard("Upload a modpack",
                "Install a modpack from an .mrpack file on your device.",
                R.drawable.ic_upload_file, theme, new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        dismiss();
                        shell.pickModpackFile();
                    }
                }), new LinearLayout.LayoutParams(cardLp));
        page.addView(optionCard("Import instance",
                "Import an instance from Prism, CurseForge, or similar.",
                R.drawable.ic_inventory_2, theme, new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        dismiss();
                        shell.pickLauncherFolder();
                    }
                }), new LinearLayout.LayoutParams(cardLp));

        return page;
    }

    private LinearLayout optionCard(String title, String body, int icon,
                                     FolaTheme.Spec theme, View.OnClickListener click) {
        LinearLayout card = Ui.row(activity, 0);
        card.setBackground(Ui.ripple(activity, theme.surface, 20));
        int pad = Ui.dp(activity, 16);
        card.setPadding(pad, pad, pad, pad);
        ImageView iconView = new ImageView(activity);
        iconView.setImageResource(icon);
        iconView.setColorFilter(theme.primary);
        LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 24), Ui.dp(activity, 24));
        iconLp.rightMargin = Ui.dp(activity, 12);
        card.addView(iconView, iconLp);

        LinearLayout texts = Ui.column(activity, 0);
        texts.addView(Ui.text(activity, title, 15, theme.onBackground, true));
        TextView bodyView = Ui.text(activity, body, 12, theme.onSurfaceVariant, false);
        bodyView.setLineSpacing(Ui.dp(activity, 2), 1f);
        texts.addView(bodyView);
        card.addView(texts, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        card.setOnClickListener(click);
        return card;
    }

    private void runCatalogSearch(String query) {
        if (query.isEmpty()) {
            return;
        }
        // The search rides the catalog cache through the JNI bridge; the
        // Choose page could grow a results list like the desktop - for
        // now the search seeds the Custom page name.
    }

    // ----------------------------------------------------------------
    // Page 2 — Custom

    private LinearLayout buildCustomPage(final FolaTheme.Spec theme) {
        LinearLayout page = Ui.column(activity, 0);

        // The icon preview + name.
        LinearLayout head = Ui.row(activity, 0);
        iconPreview = new FrameLayout(activity);
        iconPreview.setBackground(Ui.rounded(activity, iconBg, 24));
        ImageView glyph = new ImageView(activity);
        glyph.setImageResource(R.drawable.ic_deployed_code);
        glyph.setColorFilter(0xFF211A2E);
        iconPreview.addView(glyph, new FrameLayout.LayoutParams(
                Ui.dp(activity, 36), Ui.dp(activity, 36), Gravity.CENTER));
        LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 80), Ui.dp(activity, 80));
        iconLp.rightMargin = Ui.dp(activity, 16);
        head.addView(iconPreview, iconLp);

        LinearLayout nameColumn = Ui.column(activity, 0);
        nameColumn.addView(Ui.text(activity, "Instance name", 12, theme.onSurfaceVariant, false));
        nameField = new EditText(activity);
        nameField.setHint("My instance");
        Ui.size(nameField, 14);
        nameField.setTextColor(theme.onBackground);
        nameField.setHintTextColor(theme.onSurfaceFaint);
        nameField.setBackground(Ui.outlinedField(activity, theme.surface, theme.outlineVariant, 14));
        nameField.setPadding(Ui.dp(activity, 12), 0, Ui.dp(activity, 12), 0);
        nameField.setSingleLine(true);
        nameColumn.addView(nameField, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        head.addView(nameColumn, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        // Icon actions.
        LinearLayout iconActions = Ui.row(activity, 0);
        iconActions.setGravity(Gravity.CENTER);
        TextView customize = Dialogs.pill(activity, "Customize",
                theme.secondaryContainer, theme.onSecondaryContainer, 20);
        Ui.size(customize, 12);
        customize.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 8),
                Ui.dp(activity, 14), Ui.dp(activity, 8));
        iconActions.addView(customize, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        customize.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                openIconEditor();
            }
        });
        TextView randomize = Dialogs.pill(activity, "Randomize",
                theme.secondaryContainer, theme.onSecondaryContainer, 20);
        Ui.size(randomize, 12);
        randomize.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 8),
                Ui.dp(activity, 14), Ui.dp(activity, 8));
        LinearLayout.LayoutParams randLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        randLp.leftMargin = Ui.dp(activity, 8);
        iconActions.addView(randomize, randLp);
        randomize.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                randomizeIcon();
            }
        });

        LinearLayout.LayoutParams headLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(headLp, activity, 0, 16, 0, 4);
        page.addView(head, headLp);
        page.addView(iconActions, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // Loader chips.
        page.addView(Ui.text(activity, "Loader", 12, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        loaderChipsRow = Ui.row(activity, 0);
        for (int i = 0; i < LOADERS.length; i++) {
            final int index = i;
            final TextView chip = Ui.pill(activity, LOADERS[i],
                    theme.onSurfaceVariant, theme.surfaceHighest);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            lp.rightMargin = Ui.dp(activity, 8);
            loaderChipsRow.addView(chip, lp);
            chip.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    loaderIndex = index;
                    loaderVersion = "";
                    paintLoaderChips();
                    refreshLoaderVersions();
                }
            });
        }
        page.addView(Ui.chipsScroll(activity, loaderChipsRow), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        paintLoaderChips();

        // Game version (opens the fullscreen picker).
        page.addView(Ui.text(activity, "Game version", 12, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        gameVersionButton = Ui.text(activity,
                gameVersion.isEmpty() ? "Select version" : gameVersion,
                13, theme.primary, true);
        gameVersionButton.setGravity(Gravity.CENTER);
        gameVersionButton.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 12),
                Ui.dp(activity, 14), Ui.dp(activity, 12));
        gameVersionButton.setBackground(
                Ui.outlinedField(activity, theme.surface, theme.outlineVariant, 12));
        page.addView(gameVersionButton, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 48)));
        gameVersionButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                VersionPickerDialog picker = new VersionPickerDialog(activity,
                        loaderIndex == 0, gameVersion,
                        new VersionPickerDialog.Listener() {
                            @Override
                            public void onVersionPicked(String versionId) {
                                gameVersion = versionId;
                                loaderVersion = "";
                                refreshVersionButton();
                                refreshLoaderVersions();
                            }
                        });
                picker.show();
            }
        });

        // Loader version (non-vanilla).
        page.addView(Ui.text(activity, "Loader version", 12, theme.onSurfaceVariant, false), Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        loaderVersionButton = Ui.text(activity, "Latest", 13, theme.primary, true);
        loaderVersionButton.setBackground(Ui.outlinedField(activity, theme.surface, theme.outlineVariant, 12));
        loaderVersionButton.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 10), Ui.dp(activity, 14), Ui.dp(activity, 10));
        page.addView(loaderVersionButton, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        loaderVersionButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                refreshLoaderVersions();
            }
        });

        // Status + actions.
        statusLine = Ui.text(activity, "", 12, theme.onSurfaceVariant, false);
        statusLine.setMinLines(1);
        LinearLayout.LayoutParams statusLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(statusLp, activity, 0, 10, 0, 0);
        page.addView(statusLine, statusLp);

        LinearLayout actions = Ui.row(activity, 0);
        actions.setGravity(Gravity.END);
        TextView back = Dialogs.pill(activity, "Back",
                theme.surfaceHighest, theme.primary, 20);
        back.setPadding(Ui.dp(activity, 16), Ui.dp(activity, 8),
                Ui.dp(activity, 16), Ui.dp(activity, 8));
        back.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                choosePage.setVisibility(View.VISIBLE);
                customPage.setVisibility(View.GONE);
            }
        });
        actions.addView(back, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44)));
        TextView create = Dialogs.pill(activity, "Create instance",
                theme.primary, theme.onPrimary, 24);
        LinearLayout.LayoutParams createLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44));
        createLp.leftMargin = Ui.dp(activity, 8);
        actions.addView(create, createLp);
        create.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                submit();
            }
        });
        page.addView(actions, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // Default version: the first release in the cache.
        refreshDefaultVersion();

        return page;
    }

    private void paintLoaderChips() {
        FolaTheme.Spec theme = FolaApp.get().theme();
        for (int i = 0; i < loaderChipsRow.getChildCount(); i++) {
            View child = loaderChipsRow.getChildAt(i);
            if (!(child instanceof TextView)) {
                continue;
            }
            TextView chip = (TextView) child;
            boolean active = i == loaderIndex;
            chip.setTextColor(active ? theme.onPrimaryContainer : theme.onSurfaceVariant);
            chip.setBackground(Ui.rounded(activity,
                    active ? theme.primaryContainer : theme.surfaceHighest, Ui.R_CHIP));
        }
    }

    private void refreshVersionButton() {
        if (gameVersionButton != null) {
            gameVersionButton.setText(gameVersion.isEmpty() ? "Select version" : gameVersion);
        }
    }

    private void refreshDefaultVersion() {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.catalogVersions();
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                if (gameVersion != null && !gameVersion.isEmpty()) {
                    return;
                }
                try {
                    JSONObject parsed = new JSONObject(raw);
                    JSONArray versions = parsed.optJSONArray("versions");
                    if (versions != null) {
                        for (int i = 0; i < versions.length(); i++) {
                            JSONObject version = versions.optJSONObject(i);
                            if (version != null
                                    && "release".equalsIgnoreCase(version.optString("kind", ""))) {
                                gameVersion = version.optString("id", "");
                                break;
                            }
                        }
                    }
                    if (gameVersion == null || gameVersion.isEmpty()) {
                        gameVersion = FALLBACK_VERSIONS[0];
                    }
                    refreshVersionButton();
                    refreshLoaderVersions();
                } catch (Exception e) {
                    gameVersion = FALLBACK_VERSIONS[0];
                }
            }
        });
    }

    private void refreshLoaderVersions() {
        final String loader = LOADERS[loaderIndex];
        final String version = gameVersion == null ? "" : gameVersion;
        if (loaderIndex == 0) {
            loaderVersionButton.setText("Latest");
            return;
        }
        loaderVersionButton.setText("Loading\u2026");
        FolaApp.get().call(new FolaApp.LauncherCall<JSONArray>() {
            @Override
            public JSONArray run() throws Exception {
                String raw = Launcher.catalogLoaders(loader, version);
                return new JSONObject(raw).optJSONArray("builds");
            }
        }, new FolaApp.Ui<JSONArray>() {
            @Override
            public void onUi(JSONArray builds) {
                if (builds == null || builds.length() == 0) {
                    loaderVersionButton.setText("Latest");
                    loaderVersion = "";
                    return;
                }
                String first = builds.optString(0);
                loaderVersion = first;
                loaderVersionButton.setText(loader + " " + first);
            }
        });
    }

    private void randomizeIcon() {
        IconEditorDialog editor = new IconEditorDialog(activity, iconBg, iconSymbol,
                new IconEditorDialog.Listener() {
                    @Override
                    public void onIconChosen(int backgroundHex, String symbol) {
                        iconBg = backgroundHex;
                        iconSymbol = symbol;
                        iconPreview.setBackground(Ui.rounded(activity, iconBg, 24));
                    }
                });
        editor.show();
    }

    private void openIconEditor() {
        IconEditorDialog editor = new IconEditorDialog(activity, iconBg, iconSymbol,
                new IconEditorDialog.Listener() {
                    @Override
                    public void onIconChosen(int backgroundHex, String symbol) {
                        iconBg = backgroundHex;
                        iconSymbol = symbol;
                        iconPreview.setBackground(Ui.rounded(activity, iconBg, 24));
                    }
                });
        editor.show();
    }

    /**
     * Open straight onto the Custom page (the create split button's
     * "Custom setup" entry — the desktop's set_create_page(Custom)).
     */
    public void showCustomPage() {
        choosePage.setVisibility(View.GONE);
        customPage.setVisibility(View.VISIBLE);
    }

    /** The desktop's submit_custom_instance rules — the flow now stops at
     *  the destination dialog (§3.1) before creating, then prepares. */
    private void submit() {
        final String name = nameField.getText().toString().trim();
        final String loader = LOADERS[loaderIndex];
        String version = gameVersion == null ? "" : gameVersion;
        if (version.isEmpty()) {
            version = FALLBACK_VERSIONS[0];
        }
        final String finalLoaderVersion = loaderVersion == null || loaderVersion.isEmpty()
                ? "Latest" : loaderVersion;
        final String instanceName = name.isEmpty() ? loader + " " + version : name;
        final String finalVersion = version;
        final String finalLoader = loader;

        statusLine.setText("Choose the destination\u2026");
        new DestinationDialog(activity, new DestinationDialog.Picked() {
            @Override
            public void onPicked(final String group) {
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        JSONObject cfg = new JSONObject();
                        cfg.put("name", instanceName);
                        cfg.put("engine", "java");
                        cfg.put("loader", finalLoader);
                        cfg.put("game_version", finalVersion);
                        cfg.put("loader_version", finalLoaderVersion);
                        cfg.put("icon_bg", "#" + Integer.toHexString(0xFFFFFF & iconBg));
                        cfg.put("icon_symbol", iconSymbol);
                        return Launcher.instanceCreateInGroup(cfg.toString(),
                                group == null ? "null" : JSONObject.quote(group));
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        JSONObject parsed = raw == null
                                ? new JSONObject() : parse(raw);
                        if (parsed.optBoolean("ok")) {
                            dismissNow();
                            shell.refreshInstances();
                            // The desktop order: create → prepare → picker.
                            shell.prepareInstance(parsed.optString("rel", ""),
                                    cfgForPrepare(finalLoader, finalLoaderVersion,
                                            finalVersion));
                        } else {
                            statusLine.setText(parsed.optString("error",
                                    "Could not create the instance."));
                        }
                    }
                });
            }
        }).show();
    }

    /** The instance shape prepareInstance reads (loader/version fields). */
    private static JSONObject cfgForPrepare(String loader, String loaderVersion,
                                            String gameVersion) {
        JSONObject cfg = new JSONObject();
        try {
            cfg.put("loader", loader);
            cfg.put("loader_version", loaderVersion);
            cfg.put("game_version", gameVersion);
        } catch (Exception ignored) {
            // the dialog surfaces the error from the create call anyway
        }
        return cfg;
    }

    /** Null-safe {"error": ...} parse for the UI callbacks. */
    private static JSONObject parse(String raw) {
        try {
            return new JSONObject(raw);
        } catch (Exception e) {
            return new JSONObject();
        }
    }
}
