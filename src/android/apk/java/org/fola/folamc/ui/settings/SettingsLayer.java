package org.fola.folamc.ui.settings;

import android.app.Activity;
import android.graphics.Color;
import android.graphics.Typeface;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.DeviceProfile;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.MainView;
import org.fola.folamc.ui.ModeSelectView;
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.Ui;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * The Settings page — the Android voice of the desktop settings: the
 * three nav groups (Launcher / Java settings / Rust settings) with all
 * eleven sections, every row bound to settings.json through the JNI
 * bridge with instant save, live theme switching, and the same
 * master-detail layout on tablets.
 */
public final class SettingsLayer extends FrameLayout {

    /** Deep-link: show the section picker (the phone landing flow). */
    public static final int SECTION_PICKER = -1;

    public static final int SECTION_ACCOUNT = 0;
    public static final int SECTION_APPEARANCE = 1;
    public static final int SECTION_LAUNCH = 2;
    public static final int SECTION_ADVANCED = 3;
    public static final int SECTION_RESOURCES = 4;
    public static final int SECTION_TROUBLESHOOTING = 5;
    public static final int SECTION_JAVA_INSTALLATION = 6;
    public static final int SECTION_MINECRAFT = 7;
    public static final int SECTION_JAVA_OPTIONS = 8;
    public static final int SECTION_MOBILE = 9;
    public static final int SECTION_GRAPHIC_ENGINE = 10;
    public static final int SECTION_UPDATE = 11;

    private static final Object[][] NAV = {
            // {section, label, icon} — in section-id order; Update pinned
            // last exactly like the desktop's settings.
            {SECTION_ACCOUNT, "Account", R.drawable.ic_account_circle},
            {SECTION_APPEARANCE, "Appearance", R.drawable.ic_palette},
            {SECTION_LAUNCH, "Launch settings", R.drawable.ic_rocket_launch},
            {SECTION_ADVANCED, "Advanced features", R.drawable.ic_tune},
            {SECTION_RESOURCES, "Resources", R.drawable.ic_hard_drive},
            {SECTION_TROUBLESHOOTING, "Troubleshooting", R.drawable.ic_build},
            {SECTION_JAVA_INSTALLATION, "Java installation", R.drawable.ic_coffee},
            {SECTION_MINECRAFT, "Minecraft installation", R.drawable.ic_deployed_code},
            {SECTION_JAVA_OPTIONS, "Java options", R.drawable.ic_memory},
            {SECTION_MOBILE, "Mobile options", R.drawable.ic_smartphone},
            {SECTION_GRAPHIC_ENGINE, "Graphic engine", R.drawable.ic_auto_awesome},
            {SECTION_UPDATE, "Update", R.drawable.ic_cloud_sync},
    };

    private final Activity activity;
    private final MainView shell;
    private final DeviceProfile profile;

    private LinearLayout navList;
    private FrameLayout body;
    private ScrollView pickerScroll;
    private FrameLayout contentFrame;
    private TextView statusLine;
    private TextView barTitle;
    private int section = SECTION_PICKER;
    private LinearLayout sectionBody;
    private ScrollView sectionScroll;

    public SettingsLayer(Activity activity, MainView shell) {
        super(activity);
        this.activity = activity;
        this.shell = shell;
        this.profile = DeviceProfile.of(activity.getResources());
        setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        build();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        setBackgroundColor(theme.background);
        removeAllViews();

        LinearLayout panel = Ui.column(activity, theme.background);
        int width = profile.contentMaxWidthDp() > 0
                ? Ui.dp(activity, profile.contentMaxWidthDp())
                : ViewGroup.LayoutParams.MATCH_PARENT;
        FrameLayout.LayoutParams panelLp = new FrameLayout.LayoutParams(
                width, ViewGroup.LayoutParams.MATCH_PARENT);
        panelLp.gravity = Gravity.CENTER_HORIZONTAL;
        addView(panel, panelLp);

        // Top bar: back arrow + title + save status.
        LinearLayout bar = Ui.row(activity, theme.surfaceLow);
        int hpad = Ui.dp(activity, 8);
        bar.setPadding(hpad, Ui.dp(activity, 6), Ui.dp(activity, 12), Ui.dp(activity, 6));
        panel.addView(bar, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 56)));
        bar.addView(Ui.iconButton(activity, R.drawable.ic_arrow_back,
                theme.onSurfaceVariant, "Back", new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        shell.closeSettings();
                    }
                }), new LinearLayout.LayoutParams(
                Ui.dp(activity, 44), Ui.dp(activity, 44)));
        barTitle = Ui.text(activity, "Settings", 18, theme.onBackground, true);
        barTitle.setSingleLine(true);
        barTitle.setEllipsize(android.text.TextUtils.TruncateAt.END);
        bar.addView(barTitle, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        barTitle.setPadding(Ui.dp(activity, 4), 0, 0, 0);
        statusLine = Ui.text(activity, "", 12, theme.onSurfaceVariant, false);
        statusLine.setGravity(Gravity.END | Gravity.CENTER_VERTICAL);
        bar.addView(statusLine, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT));

        // Body: the picker pane + the section content. On tablets the
        // picker is a permanent left pane; on phones the two swap
        // full-width (picker first, then the section slides over it).
        body = new FrameLayout(activity);
        panel.addView(body, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        navList = Ui.column(activity, theme.surfaceLow);
        navList.setPadding(Ui.dp(activity, 8), Ui.dp(activity, 8),
                Ui.dp(activity, 8), Ui.dp(activity, 8));
        pickerScroll = new ScrollView(activity);
        pickerScroll.setFillViewport(true);
        pickerScroll.addView(navList, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        contentFrame = new FrameLayout(activity);
        contentFrame.setBackgroundColor(theme.background);

        if (profile.isTwoPane()) {
            // Master-detail: the picker is a permanent left pane, the
            // section content fills the rest (a split row, not stacked
            // frames — the opaque detail pane would cover the picker).
            LinearLayout split = Ui.row(activity, 0);
            split.addView(pickerScroll, new LinearLayout.LayoutParams(
                    Ui.dp(activity, 300), ViewGroup.LayoutParams.MATCH_PARENT));
            contentFrame.setPadding(Ui.dp(activity, 1), 0, 0, 0);
            split.addView(contentFrame, new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.MATCH_PARENT, 1f));
            body.addView(split, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        } else {
            body.addView(contentFrame, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            body.addView(pickerScroll, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            pickerScroll.setVisibility(View.GONE);
        }

        buildNav();
        openSection(SECTION_PICKER);
    }

    private void buildNav() {
        navList.removeAllViews();
        String[] groupHeaders = {
                "Launcher", "Java settings", "Rust settings",
        };
        int[] groupStarts = {0, 6, 9};
        int cursor = 0;
        for (int g = 0; g < groupHeaders.length; g++) {
            while (cursor < groupStarts[g]) {
                addNavRow(cursor);
                cursor++;
            }
            TextView header = Ui.text(activity, groupHeaders[g], 12,
                    FolaApp.get().theme().onSurfaceFaint, true);
            LinearLayout.LayoutParams hp = Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            Ui.margins(hp, activity, 16, 14, 16, 4);
            navList.addView(header, hp);
        }
        while (cursor < NAV.length) {
            addNavRow(cursor);
            cursor++;
        }
    }

    private void addNavRow(final int index) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout row = Ui.row(activity, 0);
        int pad = Ui.dp(activity, 14);
        row.setPadding(pad, pad, pad, pad);
        ImageView icon = new ImageView(activity);
        icon.setImageResource(((Integer) NAV[index][2]).intValue());
        icon.setColorFilter(theme.onSurfaceVariant);
        LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                Ui.dp(activity, 22), Ui.dp(activity, 22));
        iconLp.rightMargin = Ui.dp(activity, 12);
        row.addView(icon, iconLp);
        row.addView(Ui.text(activity, (String) NAV[index][1], 14,
                theme.onBackground, false), new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        row.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                openSection(index);
            }
        });
        row.setTag(Integer.valueOf(index));
        navList.addView(row, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    private void paintNav() {
        FolaTheme.Spec theme = FolaApp.get().theme();
        for (int i = 0; i < navList.getChildCount(); i++) {
            View child = navList.getChildAt(i);
            if (!(child instanceof LinearLayout) || child.getTag() == null) {
                continue;
            }
            LinearLayout row = (LinearLayout) child;
            int index = ((Integer) child.getTag()).intValue();
            boolean active = index == section;
            row.setBackground(active
                    ? Ui.rounded(activity, theme.secondaryContainer, Ui.R_ROW)
                    : Ui.ripple(activity, theme.surfaceLow, Ui.R_ROW));
            TextView label = (TextView) row.getChildAt(1);
            label.setTextColor(active ? theme.onSecondaryContainer : theme.onBackground);
            label.setTypeface(active ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT, Typeface.BOLD);
        }
    }

    // ----------------------------------------------------------------
    // Section plumbing

    public void open(int targetSection) {
        openSection(targetSection);
    }

    /** Route one deep-link to the picker or a section, phone-flow aware. */
    private void openSection(int target) {
        if (target == SECTION_PICKER) {
            section = SECTION_PICKER;
            paintNav();
            if (profile.isTwoPane()) {
                // Tablets keep the master-detail; only the highlight moves.
                if (contentFrame.getChildCount() == 0) {
                    mountSection(SECTION_ACCOUNT);
                }
            } else {
                // Phones: swap to the full-width picker page.
                pickerScroll.setVisibility(View.VISIBLE);
                contentFrame.setVisibility(View.GONE);
                Motion.stagger(navList, 36);
            }
            barTitle.setText("Settings");
            // Discord Rich Presence parity: the desktop's presence maps
            // an open Settings page to Activity::settings(label).
            FolaApp.discordScreen("settings", "Settings");
            return;
        }

        section = target;
        paintNav();
        if (profile.isTwoPane()) {
            mountSection(target);
        } else {
            // Phones: slide the section page over the picker.
            pickerScroll.setVisibility(View.GONE);
            contentFrame.setVisibility(View.VISIBLE);
            mountSection(target);
        }
        barTitle.setText((String) NAV[target][1]);
        // Discord Rich Presence parity: the section's nav label, exactly
        // the desktop's Activity::settings(section label).
        FolaApp.discordScreen("settings", (String) NAV[target][1]);
    }

    /** Build the section content (with the entrance animation). */
    private void mountSection(int target) {
        FolaTheme.Spec theme = FolaApp.get().theme();
        contentFrame.removeAllViews();

        sectionScroll = new ScrollView(activity);
        sectionBody = Ui.column(activity, 0);
        int hpad = Ui.dp(activity, 20);
        sectionBody.setPadding(hpad, Ui.dp(activity, 18), hpad, Ui.dp(activity, 24));
        sectionScroll.addView(sectionBody, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        contentFrame.addView(sectionScroll, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        sectionHeader((String) NAV[target][1],
                "Changes save to settings.json the moment you make them.");

        switch (target) {
            case SECTION_ACCOUNT:
                buildAccount();
                break;
            case SECTION_APPEARANCE:
                buildAppearance();
                break;
            case SECTION_LAUNCH:
                buildLaunch();
                break;
            case SECTION_ADVANCED:
                buildAdvanced();
                break;
            case SECTION_RESOURCES:
                buildResources();
                break;
            case SECTION_TROUBLESHOOTING:
                buildTroubleshooting();
                break;
            case SECTION_UPDATE:
                buildUpdate();
                break;
            case SECTION_JAVA_INSTALLATION:
                buildJavaInstallation();
                break;
            case SECTION_MINECRAFT:
                buildMinecraft();
                break;
            case SECTION_JAVA_OPTIONS:
                buildJavaOptions();
                break;
            case SECTION_MOBILE:
                buildMobileOptions();
                break;
            default:
                buildGraphicEngine();
                break;
        }

        // The section's blocks rise in with the expressive stagger.
        Motion.stagger(sectionBody, 44);
    }

    /**
     * The Android back route: section -> picker -> close. True when the
     * layer consumed the press; false hands it to the shell to close.
     */
    public boolean onBack() {
        if (profile.isTwoPane()) {
            return false;
        }
        if (section != SECTION_PICKER) {
            openSection(SECTION_PICKER);
            return true;
        }
        return false;
    }

    public void close() {
        // The layer itself is dismissed by the shell (animated out there).
    }

    // ----------------------------------------------------------------
    // Building blocks

    private void sectionHeader(String title, String supporting) {
        FolaTheme.Spec theme = FolaApp.get().theme();
        sectionBody.addView(Ui.text(activity, title, 22, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        TextView sub = Ui.text(activity, supporting, 12, theme.onSurfaceVariant, false);
        sub.setLineSpacing(Ui.dp(activity, 2), 1f);
        LinearLayout.LayoutParams subLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(subLp, activity, 0, 2, 0, 12);
        sectionBody.addView(sub, subLp);
    }

    private LinearLayout block(String title, String supporting) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout block = Ui.column(activity, 0);
        block.setBackground(Ui.rounded(activity, theme.surface, 16));
        int pad = Ui.dp(activity, 16);
        block.setPadding(pad, pad, pad, pad);
        LinearLayout.LayoutParams blockLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        Ui.margins(blockLp, activity, 0, 0, 0, 14);
        block.setLayoutParams(blockLp);
        if (title != null) {
            LinearLayout header = Ui.row(activity, 0);
            android.view.View badge = new android.view.View(activity);
            badge.setBackground(Ui.rounded(activity, theme.secondaryContainer, 13));
            header.addView(badge, new LinearLayout.LayoutParams(
                    Ui.dp(activity, 26), Ui.dp(activity, 26)));
            LinearLayout texts = Ui.column(activity, 0);
            texts.addView(Ui.text(activity, title, 15, theme.onBackground, true));
            if (supporting != null) {
                texts.addView(Ui.text(activity, supporting, 12, theme.onSurfaceVariant, false));
            }
            LinearLayout.LayoutParams textsLp = new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            textsLp.leftMargin = Ui.dp(activity, 12);
            header.addView(texts, textsLp);
            block.addView(header, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
        return block;
    }

    private LinearLayout row(String label, String supporting) {
        FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout row = Ui.column(activity, 0);
        row.setPadding(0, Ui.dp(activity, 10), 0, Ui.dp(activity, 10));
        row.addView(Ui.text(activity, label, 14, theme.onBackground, false));
        if (supporting != null) {
            row.addView(Ui.text(activity, supporting, 12, theme.onSurfaceFaint, false));
        }
        return row;
    }

    private LinearLayout switchRow(String label, String supporting, boolean checked,
                                   final SwitchChange onChange) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout holder = row(label, supporting);
        LinearLayout line = Ui.row(activity, 0);
        // The label already sits above; the toggle line aligns it right.
        line.addView(new View(activity), new LinearLayout.LayoutParams(
                0, 1, 1f));
        final boolean[] state = {checked};
        final TextView toggle = Ui.text(activity, checked ? "On" : "Off", 13,
                checked ? theme.primary : theme.onSurfaceVariant, true);
        toggle.setBackground(Ui.ripple(activity, checked
                ? theme.primaryContainer : theme.surfaceHighest, 20));
        toggle.setPadding(Ui.dp(activity, 16), Ui.dp(activity, 8), Ui.dp(activity, 16), Ui.dp(activity, 8));
        line.addView(toggle, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        toggle.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                state[0] = !state[0];
                toggle.setText(state[0] ? "On" : "Off");
                toggle.setTextColor(state[0] ? theme.primary : theme.onSurfaceVariant);
                toggle.setBackground(Ui.ripple(activity, state[0]
                        ? theme.primaryContainer : theme.surfaceHighest, 20));
                onChange.onChange(state[0]);
            }
        });
        holder.addView(line, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return holder;
    }

    private interface SwitchChange {
        void onChange(boolean value);
    }

    /** Save one settings field; path is section.field. */
    private void saveField(String sectionName, String field, Object value) {
        FolaApp app = FolaApp.get();
        try {
            JSONObject settings = app.settings();
            JSONObject child = settings.optJSONObject(sectionName);
            if (child == null) {
                child = new JSONObject();
                settings.put(sectionName, child);
            }
            child.put(field, value);
        } catch (Exception ignored) {
            return;
        }
        app.saveSettings(new FolaApp.Ui<Boolean>() {
            @Override
            public void onUi(Boolean ok) {
                statusLine.setText(Boolean.TRUE.equals(ok)
                        ? "Saved" : "Could not save settings.json");
                if (Boolean.TRUE.equals(ok)) {
                    statusLine.postDelayed(new Runnable() {
                        @Override
                        public void run() {
                            statusLine.setText("");
                        }
                    }, 2500);
                }
            }
        });
    }

    // ----------------------------------------------------------------
    // Sections

    private void buildAccount() {
        final FolaTheme.Spec theme = FolaApp.get().theme();

        // The profile card.
        final JSONObject accounts = FolaApp.get().accounts();
        String username = accounts.optString("username", "Not signed in");
        String kind = accounts.optString("kind", "No active session");
        LinearLayout profile = block("Profile", null);
        LinearLayout line = Ui.row(activity, 0);
        TextView avatar = Ui.text(activity, username.isEmpty() ? "?" : username.substring(0, 1).toUpperCase(),
                20, theme.onPrimaryContainer, true);
        avatar.setGravity(Gravity.CENTER);
        avatar.setBackground(Ui.rounded(activity, theme.primaryContainer, 22));
        line.addView(avatar, new LinearLayout.LayoutParams(
                Ui.dp(activity, 44), Ui.dp(activity, 44)));
        LinearLayout who = Ui.column(activity, 0);
        who.addView(Ui.text(activity, username, 16, theme.onBackground, true));
        who.addView(Ui.text(activity, kind, 12, theme.onSurfaceVariant, false));
        LinearLayout.LayoutParams whoLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        whoLp.leftMargin = Ui.dp(activity, 12);
        line.addView(who, whoLp);
        line.addView(Ui.pill(activity, accounts.optString("status", "Not signed in"),
                theme.onSecondaryContainer, theme.secondaryContainer));
        profile.addView(line, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        sectionBody.addView(profile);

        // Saved accounts.
        LinearLayout accountsBlock = block("Accounts", null);
        JSONArray saved = accounts.optJSONArray("saved");
        if (saved == null || saved.length() == 0) {
            accountsBlock.addView(row("No saved accounts yet", "Add one below."));
        }
        for (int i = 0; saved != null && i < saved.length(); i++) {
            final JSONObject account = saved.optJSONObject(i);
            if (account == null) {
                continue;
            }
            LinearLayout item = Ui.row(activity, 0);
            item.setPadding(0, Ui.dp(activity, 10), 0, Ui.dp(activity, 10));
            String name = account.optString("name", "");
            TextView initial = Ui.text(activity,
                    name.isEmpty() ? "?" : name.substring(0, 1).toUpperCase(),
                    14, theme.onPrimaryContainer, true);
            initial.setGravity(Gravity.CENTER);
            initial.setBackground(Ui.rounded(activity, theme.primaryContainer, 18));
            item.addView(initial, new LinearLayout.LayoutParams(
                    Ui.dp(activity, 36), Ui.dp(activity, 36)));
            LinearLayout texts = Ui.column(activity, 0);
            texts.addView(Ui.text(activity, name, 14, theme.onBackground, false));
            texts.addView(Ui.text(activity, account.optString("kind", ""),
                    12, theme.onSurfaceVariant, false));
            LinearLayout.LayoutParams textsLp = new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            textsLp.leftMargin = Ui.dp(activity, 12);
            item.addView(texts, textsLp);
            final String accountName = name;
            item.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                        @Override
                        public String run() throws Exception {
                            return Launcher.accountSwitch(accountName);
                        }
                    }, new FolaApp.Ui<String>() {
                        @Override
                        public void onUi(String raw) {
                            FolaApp.get().loadAccounts(new FolaApp.Ui<Boolean>() {
                                @Override
                                public void onUi(Boolean ok) {
                                    openSection(SECTION_ACCOUNT);
                                }
                            });
                        }
                    });
                }
            });
            accountsBlock.addView(item, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
        sectionBody.addView(accountsBlock);

        // Add an account — the three methods stacked (the desktop's menu),
        // full-width so every label fits on a phone.
        LinearLayout addBlock = block("Add an account", null);
        LinearLayout addColumn = Ui.column(activity, 0);
        String[] methods = {"Microsoft account", "Ely.By account", "Offline profile"};
        for (int i = 0; i < methods.length; i++) {
            final String method = i == 0
                    ? org.fola.folamc.ui.dialogs.AddAccountDialog.METHOD_MICROSOFT
                    : i == 1 ? org.fola.folamc.ui.dialogs.AddAccountDialog.METHOD_ELYBY
                    : org.fola.folamc.ui.dialogs.AddAccountDialog.METHOD_OFFLINE;
            TextView button = ModeSelectView.pillButton(activity, methods[i],
                    theme.secondaryContainer, theme.onSecondaryContainer, 20);
            button.setTextSize(13);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, Ui.dp(activity, 44));
            lp.topMargin = Ui.dp(activity, i == 0 ? 0 : 8);
            addColumn.addView(button, lp);
            button.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    shell.openAddAccount(method);
                }
            });
        }
        addBlock.addView(addColumn, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        sectionBody.addView(addBlock);

        // Session.
        LinearLayout sessionBlock = block("Session", null);
        LinearLayout sessionRow = Ui.row(activity, 0);
        TextView refresh = ModeSelectView.pillButton(activity, "Refresh profile",
                theme.secondaryContainer, theme.onSecondaryContainer, 20);
        refresh.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 8),
                Ui.dp(activity, 14), Ui.dp(activity, 8));
        sessionRow.addView(refresh, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44)));
        refresh.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.sessionRefresh();
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        FolaApp.get().loadAccounts(new FolaApp.Ui<Boolean>() {
                            @Override
                            public void onUi(Boolean ok) {
                                openSection(SECTION_ACCOUNT);
                            }
                        });
                    }
                });
            }
        });
        TextView signOut = ModeSelectView.pillButton(activity, "Sign out",
                theme.errorContainer, theme.onErrorContainer, 20);
        signOut.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 8),
                Ui.dp(activity, 14), Ui.dp(activity, 8));
        LinearLayout.LayoutParams outLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44));
        outLp.leftMargin = Ui.dp(activity, 8);
        sessionRow.addView(signOut, outLp);
        signOut.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.accountSignOut();
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        FolaApp.get().loadAccounts(new FolaApp.Ui<Boolean>() {
                            @Override
                            public void onUi(Boolean ok) {
                                openSection(SECTION_ACCOUNT);
                            }
                        });
                    }
                });
            }
        });
        sessionBlock.addView(sessionRow, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        sectionBody.addView(sessionBlock);
    }

    private void buildAppearance() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout paletteBlock = block("Theme palette", null);
        LinearLayout swatchRow = new LinearLayout(activity);
        swatchRow.setOrientation(LinearLayout.HORIZONTAL);
        String currentLabel = FolaApp.optString(FolaApp.get().settings(),
                "appearance", "theme", "baseline");
        for (int i = 0; i < FolaTheme.THEME_NAMES.length; i++) {
            final int index = i;
            String label = FolaTheme.THEME_NAMES[i];
            boolean selectedOne = FolaTheme.settingsLabelToThemeId(label).equals(currentLabel);
            android.view.View swatch = new android.view.View(activity);
            int color = FolaTheme.specOf(
                    FolaTheme.settingsLabelToThemeId(label), "dark", "standard").primary;
            swatch.setBackground(Ui.rounded(activity, selectedOne
                    ? theme.secondaryContainer : theme.surfaceHighest, 14));
            android.widget.FrameLayout cell = new android.widget.FrameLayout(activity);
            android.view.View dot = new android.view.View(activity);
            dot.setBackground(Ui.rounded(activity, color, 26));
            int dotSize = Ui.dp(activity, 26);
            android.widget.FrameLayout.LayoutParams dotLp =
                    new android.widget.FrameLayout.LayoutParams(dotSize, dotSize, Gravity.CENTER);
            cell.addView(dot, dotLp);
            cell.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    saveField("appearance", "theme",
                            FolaTheme.settingsLabelToThemeId(FolaTheme.THEME_NAMES[index]));
                    FolaApp.get().applyThemeFromSettings();
                    openSection(SECTION_APPEARANCE);
                }
            });
            LinearLayout.LayoutParams cellLp = new LinearLayout.LayoutParams(
                    Ui.dp(activity, 44), Ui.dp(activity, 44));
            cellLp.rightMargin = Ui.dp(activity, 8);
            swatchRow.addView(cell, cellLp);
        }
        paletteBlock.addView(swatchRow, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        android.widget.HorizontalScrollView scroll = new android.widget.HorizontalScrollView(activity);
        scroll.removeAllViews();
        scroll.addView(swatchRow);
        paletteBlock.addView(scroll, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        String mode = FolaApp.optString(FolaApp.get().settings(), "appearance", "mode", "dark");
        paletteBlock.addView(chipPair("Mode", new String[]{"Light", "Dark"},
                "dark".equals(mode) ? 1 : 0, new ChipPick() {
                    @Override
                    public void onPick(int index) {
                        saveField("appearance", "mode", index == 1 ? "dark" : "light");
                        FolaApp.get().applyThemeFromSettings();
                    }
                }));
        String contrast = FolaApp.optString(FolaApp.get().settings(), "appearance", "contrast", "standard");
        paletteBlock.addView(chipPair("Contrast", new String[]{"Standard", "Medium", "High"},
                "high".equals(contrast) ? 2 : "medium".equals(contrast) ? 1 : 0, new ChipPick() {
                    @Override
                    public void onPick(int index) {
                        saveField("appearance", "contrast",
                                index == 2 ? "high" : index == 1 ? "medium" : "standard");
                    }
                }));
        paletteBlock.addView(row("Applied instantly and remembered across restarts.", null));
        sectionBody.addView(paletteBlock);
    }

    private interface ChipPick {
        void onPick(int index);
    }

    private LinearLayout chipPair(String label, String[] options, int selected,
                                  final ChipPick onPick) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout holder = row(label, null);
        LinearLayout chips = Ui.row(activity, 0);
        for (int i = 0; i < options.length; i++) {
            final int index = i;
            final TextView chip = Ui.pill(activity, options[i],
                    i == selected ? theme.onPrimaryContainer : theme.onSurfaceVariant,
                    i == selected ? theme.primaryContainer : theme.surfaceHighest);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            lp.rightMargin = Ui.dp(activity, 8);
            chips.addView(chip, lp);
            chip.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    onPick.onPick(index);
                }
            });
        }
        holder.addView(chips, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return holder;
    }

    private void buildLaunch() {
        String page = FolaApp.optString(FolaApp.get().settings(), "behavior", "default_page", "home");
        LinearLayout block = block("Open the launcher on", null);
        block.addView(chipPair(null, new String[]{"Home", "Discover"},
                "discover".equals(page) ? 1 : 0, new ChipPick() {
                    @Override
                    public void onPick(int index) {
                        saveField("behavior", "default_page", index == 1 ? "discover" : "home");
                    }
                }));
        boolean keepOpen = FolaApp.optBoolean(FolaApp.get().settings(),
                "behavior", "keep_open_on_launch", true);
        block.addView(switchRow("Keep the launcher open after launch",
                "The game launch pipeline reads this when it ships.",
                keepOpen, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField("behavior", "keep_open_on_launch", Boolean.valueOf(value));
                    }
                }));
        boolean autoUpdate = FolaApp.optBoolean(FolaApp.get().settings(),
                "auto_update", null, true);
        block.addView(switchRow("Refresh catalogs automatically on start",
                null, autoUpdate, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField(null, "auto_update", Boolean.valueOf(value));
                    }
                }));
        sectionBody.addView(block);
    }

    private void buildAdvanced() {
        LinearLayout block = block("Power-user switches", null);
        boolean workOffline = FolaApp.optBoolean(FolaApp.get().settings(),
                "advanced", "work_offline", false);
        block.addView(switchRow("Work offline",
                "Start with only the cached catalog data.",
                workOffline, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField("advanced", "work_offline", Boolean.valueOf(value));
                    }
                }));
        boolean verbose = FolaApp.optBoolean(FolaApp.get().settings(),
                "advanced", "verbose_logging", false);
        block.addView(switchRow("Verbose launcher logging",
                "Applies on the next start.",
                verbose, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField("advanced", "verbose_logging", Boolean.valueOf(value));
                    }
                }));
        boolean snapshots = FolaApp.optBoolean(FolaApp.get().settings(),
                "advanced", "show_snapshots_default", false);
        block.addView(switchRow("Show snapshots by default",
                "The game version picker opens with Snapshots visible too.",
                snapshots, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField("advanced", "show_snapshots_default", Boolean.valueOf(value));
                    }
                }));
        boolean discord = FolaApp.optBoolean(FolaApp.get().settings(),
                "advanced", "discord_rich_presence", true);
        block.addView(switchRow("Discord Rich Presence",
                "Show the launcher's current screen on your Discord profile. "
                        + "Desktop-only: the IPC socket does not exist on Android.",
                discord, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField("advanced", "discord_rich_presence", Boolean.valueOf(value));
                    }
                }));
        final EditText clientId = new EditText(activity);
        clientId.setHint("Custom application ID (leave empty for the built-in one)");
        clientId.setTextSize(13);
        clientId.setTextColor(FolaApp.get().theme().onBackground);
        clientId.setHintTextColor(FolaApp.get().theme().onSurfaceFaint);
        clientId.setBackground(Ui.outlinedField(activity,
                FolaApp.get().theme().surface, FolaApp.get().theme().outlineVariant, 14));
        clientId.setPadding(Ui.dp(activity, 12), 0, Ui.dp(activity, 12), 0);
        clientId.setSingleLine(true);
        clientId.setText(FolaApp.optString(FolaApp.get().settings(),
                "advanced", "discord_client_id", ""));
        LinearLayout idRow = row("Custom Discord application ID (optional)", null);
        idRow.addView(clientId, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        clientId.setOnFocusChangeListener(new View.OnFocusChangeListener() {
            @Override
            public void onFocusChange(View v, boolean hasFocus) {
                if (!hasFocus) {
                    saveField("advanced", "discord_client_id", clientId.getText().toString());
                }
            }
        });
        block.addView(idRow);
        sectionBody.addView(block);
    }

    private void buildResources() {
        final LinearLayout block = block("Storage", null);
        final LinearLayout rows = Ui.column(activity, 0);
        block.addView(rows, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        sectionBody.addView(block);

        FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
            @Override
            public JSONObject run() throws Exception {
                return new JSONObject(Launcher.storageScan());
            }
        }, new FolaApp.Ui<JSONObject>() {
            @Override
            public void onUi(JSONObject scan) {
                rows.removeAllViews();
                if (scan == null) {
                    rows.addView(row("Could not measure the launcher folders.", null));
                    return;
                }
                rows.addView(row("Instances",
                        Ui.humanBytes(scan.optLong("instances"))));
                rows.addView(row("Shared assets (jars, indexes, objects)",
                        Ui.humanBytes(scan.optLong("assets"))));
                rows.addView(row("Catalog cache (JSON + icons)",
                        Ui.humanBytes(scan.optLong("catalog"))));
                rows.addView(row("Total launcher data",
                        Ui.humanBytes(scan.optLong("total"))));
            }
        });

        LinearLayout caches = block("Caches", null);
        caches.addView(actionButton("Clear icon cache", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.cacheClear("icons");
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        statusLine.setText("Icon cache cleared.");
                    }
                });
            }
        }));
        caches.addView(actionButton("Clear catalog cache", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.cacheClear("catalog");
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        statusLine.setText("Catalog cache cleared.");
                    }
                });
            }
        }));
        caches.addView(actionButton("Rescan", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                openSection(SECTION_RESOURCES);
            }
        }));
        sectionBody.addView(caches);
    }

    private android.view.View actionButton(String label, View.OnClickListener click) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        TextView button = ModeSelectView.pillButton(activity, label,
                theme.secondaryContainer, theme.onSecondaryContainer, 20);
        button.setTextSize(13);
        button.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 8),
                Ui.dp(activity, 14), Ui.dp(activity, 8));
        button.setOnClickListener(click);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44));
        lp.topMargin = Ui.dp(activity, 6);
        button.setLayoutParams(lp);
        return button;
    }

    private void buildTroubleshooting() {
        LinearLayout quick = block("Quick fixes", null);
        quick.addView(actionButton("Re-fetch catalogs", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                statusLine.setText("Fetching catalogs...");
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.catalogFetchAll();
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        statusLine.setText("Catalogs updated.");
                    }
                });
            }
        }));
        quick.addView(actionButton("Re-scan instances", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                FolaApp.get().call(new FolaApp.LauncherCall<Integer>() {
                    @Override
                    public Integer run() throws Exception {
                        return new JSONArray(Launcher.instancesList()).length();
                    }
                }, new FolaApp.Ui<Integer>() {
                    @Override
                    public void onUi(Integer count) {
                        statusLine.setText("Found " + count + " instance(s).");
                    }
                });
            }
        }));
        quick.addView(actionButton("Repair folders", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() throws Exception {
                        return Launcher.repairFolders();
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        statusLine.setText("The launcher folders were rebuilt.");
                    }
                });
            }
        }));
        sectionBody.addView(quick);

        final LinearLayout info = block("System information", null);
        sectionBody.addView(info);
        FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
            @Override
            public JSONObject run() throws Exception {
                JSONObject versionInfo = new JSONObject(Launcher.versionInfo());
                JSONObject runtime = new JSONObject(Launcher.javaRuntimeInfo());
                versionInfo.put("runtime", runtime);
                return versionInfo;
            }
        }, new FolaApp.Ui<JSONObject>() {
            @Override
            public void onUi(JSONObject infoJson) {
                if (infoJson == null) {
                    return;
                }
                JSONObject runtime = infoJson.optJSONObject("runtime");
                info.addView(row("Launcher version", "v" + infoJson.optString("launcher", "")));
                info.addView(row("Mobile engine", infoJson.optString("engine", "")));
                info.addView(row("Operating system", "Android"));
                info.addView(row("Java runtime", runtime != null && runtime.optBoolean("found")
                        ? runtime.optString("version", "Found")
                        : runtime != null ? runtime.optString("mobile_note", "Not found")
                        : "Probing..."));
                info.addView(row("Data folder", runtime != null
                        ? runtime.optString("data_dir", "") : ""));
            }
        });
    }

    /**
     * Settings ▸ Update — the desktop's FolaAssets check: the current
     * version, the "Check for updates" action, and (when the index
     * publishes a newer verid) the download offer. The check remembers
     * itself in settings.json exactly like the desktop.
     */
    private void buildUpdate() {
        final LinearLayout current = block("This installation", null);
        current.addView(row("Launcher version", "v" + FolaApp.get().version()));
        sectionBody.addView(current);

        final LinearLayout updateBlock = block("FolaAssets updates", null);
        sectionBody.addView(updateBlock);

        final TextView status = Ui.text(activity,
                "The last check: reading settings…", 13,
                FolaApp.get().theme().onSurfaceVariant, false);
        status.setLineSpacing(Ui.dp(activity, 2), 1f);
        LinearLayout.LayoutParams statusLp = Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        statusLp.bottomMargin = Ui.dp(activity, 6);
        updateBlock.addView(status, statusLp);

        // The remembered state from settings.json (before the first
        // check of this open).
        JSONObject settings = FolaApp.get().settings();
        JSONObject updater = settings == null ? null
                : settings.optJSONObject("updater");
        if (updater != null) {
            String last = updater.optString("last_check", "");
            String known = updater.optString("known_latest", "");
            String date = updater.optString("known_release_date", "");
            status.setText("The last check: " + (last.isEmpty() ? "Never" : last)
                    + (known.isEmpty() ? "" : " \u00B7 latest seen: " + known)
                    + (date.isEmpty() ? "" : " \u00B7 released " + date));
        } else {
            status.setText("The last check: Never");
        }

        updateBlock.addView(actionButton("Check for updates", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                status.setText("Checking\u2026");
                FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
                    @Override
                    public JSONObject run() throws Exception {
                        return new JSONObject(Launcher.launcherUpdateCheck());
                    }
                }, new FolaApp.Ui<JSONObject>() {
                    @Override
                    public void onUi(JSONObject result) {
                        if (result == null || result.has("error")) {
                            status.setText(result == null
                                    ? "The check failed."
                                    : result.optString("error"));
                            return;
                        }
                        String latest = result.optString("latest", "");
                        String date = result.optString("release_date", "");
                        boolean outdated = result.optBoolean("outdated", false);
                        if (latest.isEmpty()) {
                            status.setText("The assets index publishes no versions yet.");
                            return;
                        }
                        String line = "Latest: " + latest
                                + (date.isEmpty() ? "" : " \u00B7 released " + date);
                        if (outdated) {
                            line += " \u2014 an update is available.";
                            offerDownload(updateBlock, latest);
                        } else {
                            line += " \u2014 you are on the latest version.";
                        }
                        status.setText(line);
                    }
                });
            }
        }));
    }

    /** The "Download update" row, offered once a check reports the build
     * outdated (the artifact lands in the launcher's update folder; on
     * Android the user installs the newer APK on top). */
    private void offerDownload(final LinearLayout updateBlock, final String version) {
        // One offer per open — drop a previous row first.
        View[] existing = new View[updateBlock.getChildCount()];
        for (int i = 0; i < existing.length; i++) {
            existing[i] = updateBlock.getChildAt(i);
        }
        for (View child : existing) {
            if (child instanceof TextView
                    && "Download update".equals(((TextView) child).getText().toString())) {
                updateBlock.removeView(child);
            }
        }
        final FolaTheme.Spec theme = FolaApp.get().theme();
        TextView download = ModeSelectView.pillButton(activity, "Download update",
                theme.primary, theme.onPrimary, 20);
        LinearLayout.LayoutParams downloadLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 46));
        downloadLp.topMargin = Ui.dp(activity, 4);
        updateBlock.addView(download, downloadLp);
        download.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                download.setText("Downloading " + version + "\u2026");
                FolaApp.get().call(new FolaApp.LauncherCall<JSONObject>() {
                    @Override
                    public JSONObject run() throws Exception {
                        return new JSONObject(Launcher.launcherUpdateDownload());
                    }
                }, new FolaApp.Ui<JSONObject>() {
                    @Override
                    public void onUi(JSONObject result) {
                        if (result != null && result.optBoolean("ok")) {
                            String path = result.optString("path", "");
                            if (activity instanceof org.fola.folamc.MainActivity
                                    && !path.isEmpty()) {
                                ((org.fola.folamc.MainActivity) activity)
                                        .pickExportDestination(path,
                                                "FolaMC-" + version + ".apk",
                                                "application/vnd.android.package-archive");
                            } else {
                                download.setText("Download update");
                            }
                        } else {
                            download.setText("Download update");
                            if (shell != null && result != null) {
                                shell.showNotice(result.optString("error",
                                        "The download failed."));
                            }
                        }
                    }
                });
            }
        });
    }

    private void buildJavaInstallation() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout block = block("Detected runtime", null);
        sectionBody.addView(block);

        String javaPath = FolaApp.optString(FolaApp.get().settings(), "java", "java_path", "");
        final EditText pathField = new EditText(activity);
        pathField.setHint("Path to the java executable (empty = auto-detect)");
        pathField.setTextSize(13);
        pathField.setTextColor(theme.onBackground);
        pathField.setHintTextColor(theme.onSurfaceFaint);
        pathField.setBackground(Ui.outlinedField(activity, theme.surface, theme.outlineVariant, 14));
        pathField.setPadding(Ui.dp(activity, 12), 0, Ui.dp(activity, 12), 0);
        pathField.setSingleLine(true);
        pathField.setText(javaPath);
        LinearLayout pathRow = row("Custom java path", null);
        pathRow.addView(pathField, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        pathField.setOnFocusChangeListener(new View.OnFocusChangeListener() {
            @Override
            public void onFocusChange(View v, boolean hasFocus) {
                if (!hasFocus) {
                    saveField("java", "java_path", pathField.getText().toString());
                }
            }
        });
        block.addView(pathRow);

        boolean autoPick = FolaApp.optBoolean(FolaApp.get().settings(),
                "java", "auto_pick_runtime", true);
        block.addView(switchRow("Auto-pick the detected runtime",
                null, autoPick, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField("java", "auto_pick_runtime", Boolean.valueOf(value));
                    }
                }));

        // ── JavaManager (nightly-1 parity): the managed installs live in
        //    folamc/JavaManager/ (downloaded.json / javasource.json, the
        //    Mojang / Azul / Adoptium providers).
        LinearLayout manager = block("JavaManager", null);
        sectionBody.addView(manager);

        final LinearLayout javas = Ui.column(activity, 0);
        manager.addView(javas, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        loadJavaManager(javas);

        LinearLayout actions = Ui.row(activity);
        actions.setPadding(0, Ui.dp(activity, 10), 0, Ui.dp(activity, 10));
        TextView install = org.fola.folamc.ui.ModeSelectView.pillButton(activity,
                "Install Java\u2026", theme.primary, theme.onPrimary, 22);
        actions.addView(install, new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        install.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                new org.fola.folamc.ui.dialogs.JavaPickerDialog(activity, null, null,
                        new Runnable() {
                            @Override
                            public void run() {
                                loadJavaManager(javas);
                            }
                        }).show();
            }
        });
        TextView refresh = org.fola.folamc.ui.ModeSelectView.pillButton(activity,
                "Refresh sources", theme.secondaryContainer,
                theme.onSecondaryContainer, 22);
        LinearLayout.LayoutParams refreshLp = new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        refreshLp.leftMargin = Ui.dp(activity, 10);
        actions.addView(refresh, refreshLp);
        refresh.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() {
                        return Launcher.javaSourcesRefresh();
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        loadJavaManager(javas);
                    }
                });
            }
        });
        manager.addView(actions, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // ── The engine's Android JVM runtimes: the bionic OpenJDK builds
        //    the mobile engine launches with (folamc/engine/jres/). The
        //    JavaManager's Mojang/Azul/Adoptium trees are desktop Linux
        //    builds and cannot run on Android.
        LinearLayout engineBlock = block("Android JVM runtimes", null);
        sectionBody.addView(engineBlock);
        final LinearLayout bundles = Ui.column(activity, 0);
        engineBlock.addView(bundles, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        loadEngineBundles(bundles);
    }

    /** The engine runtime list: install / progress / uninstall per row. */
    private void loadEngineBundles(final LinearLayout list) {
        FolaApp.get().call(new FolaApp.LauncherCall<JSONArray>() {
            @Override
            public JSONArray run() throws Exception {
                return new JSONObject(Launcher.engineBundles()).optJSONArray("bundles");
            }
        }, new FolaApp.Ui<JSONArray>() {
            @Override
            public void onUi(JSONArray bundles) {
                final FolaTheme.Spec theme = FolaApp.get().theme();
                list.removeAllViews();
                if (bundles == null || bundles.length() == 0) {
                    list.addView(Ui.text(activity,
                            "The Android runtimes list is unavailable.",
                            13, theme.onSurfaceVariant, false), Ui.linear(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));
                    return;
                }
                for (int i = 0; i < bundles.length(); i++) {
                    final JSONObject bundle = bundles.optJSONObject(i);
                    if (bundle == null) {
                        continue;
                    }
                    LinearLayout row = Ui.row(activity);
                    row.setPadding(0, Ui.dp(activity, 10), 0, Ui.dp(activity, 10));
                    LinearLayout texts = Ui.column(activity, 0);
                    texts.addView(Ui.text(activity,
                            bundle.optString("id", "") + "  ·  "
                                    + bundle.optString("version", ""),
                            14, theme.onBackground, true));
                    texts.addView(Ui.text(activity, bundle.optString("needed_for", "")
                            + (bundle.optBoolean("installed", false)
                                    ? "  ·  installed, "
                                            + bundle.optLong("size_mib", 0) + " MiB"
                                    : "  ·  " + bundle.optLong("download_mib", 0)
                                            + " MiB download"),
                            11, theme.onSurfaceFaint, false));
                    row.addView(texts, new LinearLayout.LayoutParams(0,
                            LinearLayout.LayoutParams.WRAP_CONTENT, 1f));

                    final boolean installed = bundle.optBoolean("installed", false);
                    TextView action = org.fola.folamc.ui.ModeSelectView.pillButton(
                            activity, installed ? "Uninstall" : "Install",
                            installed ? theme.surfaceHigh : theme.primary,
                            installed ? theme.onSurfaceVariant : theme.onPrimary, 18);
                    action.setPadding(Ui.dp(activity, 22), 0, Ui.dp(activity, 22), 0);
                    action.setOnClickListener(new View.OnClickListener() {
                        @Override
                        public void onClick(View v) {
                            if (installed) {
                                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                                    @Override
                                    public String run() {
                                        return Launcher.engineUninstall(
                                                bundle.optString("id", ""));
                                    }
                                }, new FolaApp.Ui<String>() {
                                    @Override
                                    public void onUi(String raw) {
                                        loadEngineBundles(list);
                                    }
                                });
                            } else {
                                installEngineBundle(bundle.optString("id", ""), list);
                            }
                        }
                    });
                    row.addView(action, new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 40)));
                    list.addView(row, Ui.linear(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));
                }
            }
        });
    }

    /** Install one runtime, painting its progress into its row. */
    private void installEngineBundle(final String id, final LinearLayout list) {
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() {
                return Launcher.engineInstallStart(id);
            }
        }, new FolaApp.Ui<String>() {
            @Override
            public void onUi(String raw) {
                try {
                    JSONObject started = new JSONObject(raw);
                    if (started.has("error")) {
                        return; // the refreshed list will not show it
                    }
                } catch (Exception ignored) {
                    // polling below still tells the story
                }
                pollEngineInstall(id, list);
            }
        });
    }

    /** Poll the install progress until it finishes, then reload. */
    private void pollEngineInstall(final String id, final LinearLayout list) {
        final android.os.Handler timer = new android.os.Handler();
        final Runnable[] tick = new Runnable[1];
        tick[0] = new Runnable() {
            @Override
            public void run() {
                FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                    @Override
                    public String run() {
                        return Launcher.engineInstallStatus();
                    }
                }, new FolaApp.Ui<String>() {
                    @Override
                    public void onUi(String raw) {
                        boolean stillRunning = false;
                        try {
                            JSONObject state = new JSONObject(raw);
                            stillRunning = state.optBoolean("running", false);
                            if (id.equals(state.optString("id", ""))) {
                                long done = state.optLong("done", 0);
                                long total = state.optLong("total", 0);
                                long percent = total > 0
                                        ? Math.min(99, done * 100 / total) : 0;
                                statusLine.setText("Installing " + id + "… " + percent + "%");
                            }
                            if (!stillRunning && state.has("error")
                                    && !state.isNull("error")) {
                                statusLine.setText(state.optString("error", "The install failed."));
                            }
                        } catch (Exception ignored) {
                            // polling errors just stop the loop
                        }
                        if (stillRunning) {
                            timer.postDelayed(tick[0], 500);
                        } else {
                            loadEngineBundles(list);
                        }
                    }
                });
            }
        };
        tick[0].run();
    }

    /** The JavaManager list: provider, version, size, uninstall per row. */
    private void loadJavaManager(final LinearLayout javas) {
        FolaApp.get().call(new FolaApp.LauncherCall<JSONArray>() {
            @Override
            public JSONArray run() throws Exception {
                return new JSONObject(Launcher.javaDownloaded()).optJSONArray("javas");
            }
        }, new FolaApp.Ui<JSONArray>() {
            @Override
            public void onUi(JSONArray javasList) {
                final FolaTheme.Spec theme = FolaApp.get().theme();
                javas.removeAllViews();
                if (javasList == null || javasList.length() == 0) {
                    TextView empty = Ui.text(activity,
                            "No managed Javas yet \u2014 Install Java\u2026 downloads one "
                                    + "into folamc/JavaManager/.",
                            13, theme.onSurfaceVariant, false);
                    javas.addView(empty, Ui.linear(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));
                    return;
                }
                for (int i = 0; i < javasList.length(); i++) {
                    final JSONObject entry = javasList.optJSONObject(i);
                    if (entry == null) {
                        continue;
                    }
                    LinearLayout jrow = Ui.row(activity);
                    jrow.setPadding(0, Ui.dp(activity, 10), 0, Ui.dp(activity, 10));
                    LinearLayout texts = Ui.column(activity, 0);
                    LinearLayout.LayoutParams textsLp = new LinearLayout.LayoutParams(0,
                            ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
                    texts.addView(Ui.text(activity,
                            providerLabel(entry.optString("provider", "")) + "  "
                                    + entry.optString("version", ""),
                            14, theme.onBackground, true));
                    texts.addView(Ui.text(activity,
                            entry.optLong("size_mib", 0) + " MiB in folamc/JavaManager/",
                            11, theme.onSurfaceFaint, false));
                    jrow.addView(texts, textsLp);
                    jrow.addView(Ui.iconButton(activity, R.drawable.ic_close,
                            theme.error, "Uninstall " + entry.optString("version", ""),
                            new View.OnClickListener() {
                                @Override
                                public void onClick(View v) {
                                    FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                                        @Override
                                        public String run() {
                                            return Launcher.javaUninstall(
                                                    entry.optString("provider", ""),
                                                    entry.optString("version", ""));
                                        }
                                    }, new FolaApp.Ui<String>() {
                                        @Override
                                        public void onUi(String raw) {
                                            loadJavaManager(javas);
                                        }
                                    });
                                }
                            }), new LinearLayout.LayoutParams(
                            Ui.dp(activity, 44), Ui.dp(activity, 44)));
                    javas.addView(jrow, Ui.linear(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));
                }
            }
        });
    }

    private static String providerLabel(String provider) {
        if ("mojang".equals(provider)) {
            return "Mojang";
        }
        if ("azul".equals(provider)) {
            return "Azul";
        }
        if ("adoptium".equals(provider)) {
            return "Adoptium";
        }
        return provider;
    }

    private void buildMinecraft() {
        final LinearLayout block = block("Client jars", null);
        sectionBody.addView(block);
        FolaApp.get().call(new FolaApp.LauncherCall<JSONArray>() {
            @Override
            public JSONArray run() throws Exception {
                return new JSONObject(Launcher.clientJars()).optJSONArray("jars");
            }
        }, new FolaApp.Ui<JSONArray>() {
            @Override
            public void onUi(JSONArray jars) {
                block.removeAllViews();
                if (jars == null || jars.length() == 0) {
                    block.addView(row("No client jars downloaded yet.",
                            "Download one below from the Mojang manifest."));
                }
                for (int i = 0; jars != null && i < jars.length(); i++) {
                    final JSONObject jar = jars.optJSONObject(i);
                    if (jar == null) {
                        continue;
                    }
                    LinearLayout item = Ui.row(activity, 0);
                    item.setPadding(0, Ui.dp(activity, 10), 0, Ui.dp(activity, 10));
                    item.addView(Ui.text(activity, jar.optString("name", ""),
                            14, FolaApp.get().theme().onBackground, false),
                            new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                    item.addView(Ui.text(activity,
                            Ui.humanBytes(jar.optLong("bytes", 0)),
                            12, FolaApp.get().theme().onSurfaceVariant, false));
                    final String jarName = jar.optString("name", "");
                    item.setOnClickListener(new View.OnClickListener() {
                        @Override
                        public void onClick(View v) {
                            FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                                @Override
                                public String run() throws Exception {
                                    return Launcher.clientJarDelete(jarName);
                                }
                            }, new FolaApp.Ui<String>() {
                                @Override
                                public void onUi(String raw) {
                                    openSection(SECTION_MINECRAFT);
                                }
                            });
                        }
                    });
                    block.addView(item, Ui.linear(
                            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
                }
                block.addView(actionButton("Rescan", new View.OnClickListener() {
                    @Override
                    public void onClick(View v) {
                        openSection(SECTION_MINECRAFT);
                    }
                }));
            }
        });

        final LinearLayout download = block("Download client jar", null);
        sectionBody.addView(download);
        FolaApp.get().call(new FolaApp.LauncherCall<JSONArray>() {
            @Override
            public JSONArray run() throws Exception {
                return new JSONObject(Launcher.catalogVersions()).optJSONArray("versions");
            }
        }, new FolaApp.Ui<JSONArray>() {
            @Override
            public void onUi(final JSONArray versions) {
                int releases = 0;
                for (int i = 0; versions != null && i < versions.length() && releases < 30; i++) {
                    JSONObject version = versions.optJSONObject(i);
                    if (version == null || !"release".equalsIgnoreCase(
                            version.optString("kind", ""))) {
                        continue;
                    }
                    final String id = version.optString("id", "");
                    download.addView(actionButton(id, new View.OnClickListener() {
                        @Override
                        public void onClick(View v) {
                            statusLine.setText("Downloading " + id + "...");
                            FolaApp.get().call(new FolaApp.LauncherCall<String>() {
                                @Override
                                public String run() throws Exception {
                                    return Launcher.clientJarDownload(id);
                                }
                            }, new FolaApp.Ui<String>() {
                                @Override
                                public void onUi(String raw) {
                                    statusLine.setText("Downloaded " + id + ".");
                                    openSection(SECTION_MINECRAFT);
                                }
                            });
                        }
                    }));
                    releases++;
                }
            }
        });
    }

    private void buildJavaOptions() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout block = block("Memory", null);

        boolean memoryAuto = FolaApp.optBoolean(FolaApp.get().settings(),
                "java", "memory_auto", true);
        block.addView(switchRow("Use the Java default memory",
                null, memoryAuto, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField("java", "memory_auto", Boolean.valueOf(value));
                    }
                }));

        block.addView(sliderRow("Minimum memory (-Xms)",
                FolaApp.optInt(FolaApp.get().settings(), "java", "min_memory_mb", 512),
                256, 16384, new SliderChange() {
                    @Override
                    public void onChange(int value) {
                        saveField("java", "min_memory_mb", Integer.valueOf(value));
                    }
                }));
        block.addView(sliderRow("Maximum memory (-Xmx)",
                FolaApp.optInt(FolaApp.get().settings(), "java", "max_memory_mb", 4096),
                256, 16384, new SliderChange() {
                    @Override
                    public void onChange(int value) {
                        saveField("java", "max_memory_mb", Integer.valueOf(value));
                    }
                }));

        String perm = String.valueOf(FolaApp.optInt(FolaApp.get().settings(),
                "java", "perm_gen_mb", 256));
        block.addView(chipPair("PermGen", new String[]{"Default", "128", "256", "512", "1024"},
                "0".equals(perm) ? 0 : "128".equals(perm) ? 1 : "256".equals(perm) ? 2
                        : "512".equals(perm) ? 3 : 4, new ChipPick() {
                    @Override
                    public void onPick(int index) {
                        int value = index == 0 ? 0 : Integer.parseInt(
                                new String[]{"0", "128", "256", "512", "1024"}[index]);
                        saveField("java", "perm_gen_mb", Integer.valueOf(value));
                    }
                }));

        LinearLayout windowRow = Ui.row(activity, 0);
        final EditText width = numberField(theme, String.valueOf(
                FolaApp.optInt(FolaApp.get().settings(), "java", "window_width", 854)));
        final EditText height = numberField(theme, String.valueOf(
                FolaApp.optInt(FolaApp.get().settings(), "java", "window_height", 480)));
        windowRow.addView(width, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        windowRow.addView(height, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        LinearLayout windowBlock = block("Window", "The default is 854x480 - Minecraft's own.");
        windowBlock.addView(windowRow, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        windowBlock.addView(row(null, "Width x Height (px)"));
        width.setOnFocusChangeListener(focusSave("java", "window_width", width));
        height.setOnFocusChangeListener(focusSave("java", "window_height", height));
        sectionBody.addView(windowBlock);

        LinearLayout launching = block("Launching", null);
        final EditText args = textField(theme,
                FolaApp.optString(FolaApp.get().settings(), "java", "custom_args", ""),
                "Extra JVM args, space separated");
        launching.addView(args, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        args.setOnFocusChangeListener(focusSave("java", "custom_args", args));
        final EditText wrapper = textField(theme,
                FolaApp.optString(FolaApp.get().settings(), "java", "launch_wrapper", ""),
                "e.g. prime-run, gamescope --");
        launching.addView(wrapper, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        wrapper.setOnFocusChangeListener(focusSave("java", "launch_wrapper", wrapper));
        boolean mangohud = FolaApp.optBoolean(FolaApp.get().settings(), "java", "mangohud", false);
        launching.addView(switchRow("MangoHUD", null, mangohud, new SwitchChange() {
            @Override
            public void onChange(boolean value) {
                saveField("java", "mangohud", Boolean.valueOf(value));
            }
        }));
        final EditText plugins = textField(theme,
                FolaApp.optString(FolaApp.get().settings(), "java", "plugins", ""),
                "Plugin jars/paths, comma separated");
        launching.addView(plugins, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        plugins.setOnFocusChangeListener(focusSave("java", "plugins", plugins));
        sectionBody.addView(launching);
        sectionBody.addView(block);
    }

    private interface SliderChange {
        void onChange(int value);
    }

    private LinearLayout sliderRow(String label, int value, int min, int max,
                                  final SliderChange onChange) {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout holder = Ui.column(activity, 0);
        holder.setPadding(0, Ui.dp(activity, 10), 0, Ui.dp(activity, 10));
        final TextView valueView = Ui.text(activity, label + "  \u00B7  " + value + " MB",
                14, theme.onBackground, false);
        holder.addView(valueView);
        android.widget.SeekBar seek = new android.widget.SeekBar(activity);
        seek.setMax((max - min) / 256);
        seek.setProgress((Math.max(min, Math.min(max, value)) - min) / 256);
        seek.setOnSeekBarChangeListener(new android.widget.SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(android.widget.SeekBar seekBar, int progress, boolean fromUser) {
                int mb = min + progress * 256;
                valueView.setText(label + "  \u00B7  " + mb + " MB");
            }

            @Override
            public void onStartTrackingTouch(android.widget.SeekBar seekBar) {
            }

            @Override
            public void onStopTrackingTouch(android.widget.SeekBar seekBar) {
                onChange.onChange(min + seekBar.getProgress() * 256);
            }
        });
        holder.addView(seek, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return holder;
    }

    private EditText textField(FolaTheme.Spec theme, String value, String hint) {
        EditText field = new EditText(activity);
        field.setTextSize(13);
        field.setTextColor(theme.onBackground);
        field.setHintTextColor(theme.onSurfaceFaint);
        field.setBackground(Ui.outlinedField(activity, theme.surface, theme.outlineVariant, 14));
        field.setPadding(Ui.dp(activity, 12), 0, Ui.dp(activity, 12), 0);
        field.setSingleLine(true);
        field.setText(value);
        field.setHint(hint);
        return field;
    }

    private EditText numberField(FolaTheme.Spec theme, String value) {
        EditText field = textField(theme, value, null);
        field.setInputType(android.text.InputType.TYPE_CLASS_NUMBER);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        lp.rightMargin = Ui.dp(activity, 8);
        field.setLayoutParams(lp);
        return field;
    }

    private View.OnFocusChangeListener focusSave(final String sectionName,
                                                final String field, final EditText input) {
        return new View.OnFocusChangeListener() {
            @Override
            public void onFocusChange(View v, boolean hasFocus) {
                if (hasFocus) {
                    return;
                }
                String raw = input.getText().toString().trim();
                try {
                    if (android.text.TextUtils.isDigitsOnly(raw) && !raw.isEmpty()) {
                        saveField(sectionName, field, Integer.valueOf(Integer.parseInt(raw)));
                    } else {
                        saveField(sectionName, field, raw);
                    }
                } catch (NumberFormatException e) {
                    saveField(sectionName, field, raw);
                }
            }
        };
    }

    private void buildMobileOptions() {
        LinearLayout block = block("Mobile options", "Mobile build - these options are live.");
        block.addView(sliderRow("Resolution scale",
                FolaApp.optInt(FolaApp.get().settings(), "rust_engine", "resolution_scale", 100),
                50, 200, new SliderChange() {
                    @Override
                    public void onChange(int value) {
                        saveField("rust_engine", "resolution_scale", Integer.valueOf(value));
                    }
                }));
        block.addView(sliderRow("Memory allocation",
                FolaApp.optInt(FolaApp.get().settings(), "rust_engine", "memory_mb", 4096),
                256, 16384, new SliderChange() {
                    @Override
                    public void onChange(int value) {
                        saveField("rust_engine", "memory_mb", Integer.valueOf(value));
                    }
                }));
        final EditText engineArgs = textField(FolaApp.get().theme(),
                FolaApp.optString(FolaApp.get().settings(), "rust_engine", "jvm_args", ""),
                "Extra engine args, space separated");
        block.addView(engineArgs, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        engineArgs.setOnFocusChangeListener(focusSave("rust_engine", "jvm_args", engineArgs));
        final EditText env = new EditText(activity);
        env.setTextSize(13);
        env.setTextColor(FolaApp.get().theme().onBackground);
        env.setHintTextColor(FolaApp.get().theme().onSurfaceFaint);
        env.setBackground(Ui.outlinedField(activity, FolaApp.get().theme().surface,
                FolaApp.get().theme().outlineVariant, 14));
        env.setPadding(Ui.dp(activity, 12), 0, Ui.dp(activity, 12), 0);
        env.setText(FolaApp.optString(FolaApp.get().settings(), "rust_engine", "renderer_env", ""));
        env.setHint("KEY=VALUE per line - LIBGL_NOERROR=1 and friends.");
        env.setMinLines(2);
        env.setGravity(Gravity.TOP);
        block.addView(env, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        env.setOnFocusChangeListener(focusSave("rust_engine", "renderer_env", env));
        sectionBody.addView(block);
    }

    private static final String[][] RENDERERS = {
            {"opengles2", "GL4ES", "The default mobile renderer - gl4es wraps desktop OpenGL for phone GPUs."},
            {"opengles3", "Krypton Wrapper", "The NG GL4ES wrapper."},
            {"opengles3_mobileglues", "MobileGlES", "Opengles 3 with the MobileGlES translation layer."},
            {"vulkan_zink", "Vulkan Zink", "Mesa Zink over Vulkan."},
            {"opengles3_desktopgl_zink_kopper", "Kopper Zink", "Desktop GL through Zink and Kopper."},
            {"gallium_virgl", "VirGL", "The VirGL guest renderer."},
            {"gallium_freedreno", "Freedreno", "The Freedreno driver for Adreno GPUs."},
            {"gallium_panfrost", "Panfrost", "The Panfrost driver for Mali GPUs."},
    };

    private void buildGraphicEngine() {
        String current = FolaApp.optString(FolaApp.get().settings(),
                "rust_engine", "renderer", "opengles2");
        LinearLayout block = block("Graphic engine", null);
        for (int i = 0; i < RENDERERS.length; i++) {
            final String id = RENDERERS[i][0];
            String name = RENDERERS[i][1];
            String description = RENDERERS[i][2];
            LinearLayout item = Ui.row(activity, 0);
            item.setPadding(0, Ui.dp(activity, 10), 0, Ui.dp(activity, 10));
            LinearLayout texts = Ui.column(activity, 0);
            texts.addView(Ui.text(activity, name, 14,
                    FolaApp.get().theme().onBackground, false));
            TextView desc = Ui.text(activity, description, 12,
                    FolaApp.get().theme().onSurfaceVariant, false);
            desc.setLineSpacing(Ui.dp(activity, 2), 1f);
            texts.addView(desc);
            item.addView(texts, new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            boolean selected = id.equals(current);
            android.view.View radio = new android.view.View(activity);
            radio.setBackground(Ui.dot(activity, selected
                    ? FolaApp.get().theme().primary
                    : FolaApp.get().theme().outlineVariant, Ui.dp(activity, 18)));
            item.addView(radio, new LinearLayout.LayoutParams(
                    Ui.dp(activity, 18), Ui.dp(activity, 18)));
            item.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    saveField("rust_engine", "renderer", id);
                    openSection(SECTION_GRAPHIC_ENGINE);
                }
            });
            block.addView(item, Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        LinearLayout options = block("Engine options", null);
        boolean isolation = FolaApp.optBoolean(FolaApp.get().settings(),
                "rust_engine", "version_isolation", false);
        options.addView(switchRow("Version isolation",
                "Isolate each instance's working directory.",
                isolation, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField("rust_engine", "version_isolation", Boolean.valueOf(value));
                    }
                }));
        boolean skipIntegrity = FolaApp.optBoolean(FolaApp.get().settings(),
                "rust_engine", "skip_integrity_check", false);
        options.addView(switchRow("Skip the game integrity check",
                null, skipIntegrity, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField("rust_engine", "skip_integrity_check", Boolean.valueOf(value));
                    }
                }));
        boolean autoJava = FolaApp.optBoolean(FolaApp.get().settings(),
                "rust_engine", "auto_pick_java_runtime", true);
        options.addView(switchRow("Auto-pick the java runtime",
                null, autoJava, new SwitchChange() {
                    @Override
                    public void onChange(boolean value) {
                        saveField("rust_engine", "auto_pick_java_runtime", Boolean.valueOf(value));
                    }
                }));
        sectionBody.addView(options);
        sectionBody.addView(block);
    }
}
