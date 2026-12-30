package org.fola.folamc.ui;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.fola.folamc.R;

import java.io.InputStream;
import java.util.ArrayList;
import java.util.List;

/**
 * The Skins tab — the desktop's layout: the 3D stage on one side (drag to
 * rotate, pinch to zoom, idle turntable), the saved skins + the nine
 * defaults on the other. On phones the stage sits above the lists; on
 * tablets the desktop's side-by-side split.
 */
public final class SkinsTab extends ScrollView {

    private static final class Preset {
        final String name;
        final int res;
        final boolean slim;

        Preset(String name, int res, boolean slim) {
            this.name = name;
            this.res = res;
            this.slim = slim;
        }
    }

    private static final Preset[] PRESETS = {
            new Preset("Steve", R.raw.skin_steve, false),
            new Preset("Alex", R.raw.skin_alex, true),
            new Preset("Ari", R.raw.skin_ari, true),
            new Preset("Efe", R.raw.skin_efe, false),
            new Preset("Kai", R.raw.skin_kai, false),
            new Preset("Makena", R.raw.skin_makena, true),
            new Preset("Noor", R.raw.skin_noor, true),
            new Preset("Sunny", R.raw.skin_sunny, false),
            new Preset("Zuri", R.raw.skin_zuri, true),
    };

    private static final int PICK_SKIN = 41;

    private final Activity activity;
    private DeviceProfile profile;
    private SkinRenderer renderer;
    private SkinRenderer.SkinTexture selected;
    private TextView selectedName;
    private final List<SkinRenderer.SkinTexture> saved = new ArrayList<SkinRenderer.SkinTexture>();
    private LinearLayout savedRow;
    private LinearLayout presetsRow;
    private boolean built;

    public SkinsTab(Activity activity) {
        this(activity, DeviceProfile.of(activity.getResources()));
    }

    public SkinsTab(Activity activity, DeviceProfile profile) {
        super(activity);
        this.activity = activity;
        this.profile = profile != null ? profile : DeviceProfile.of(activity.getResources());
        setFillViewport(true);
        setBackgroundColor(FolaApp.get().theme().background);
        build();
    }

    /**
     * Re-flow the stage/lists split on rotation/fold. The picked skin and
     * saved-skin list survive the rebuild.
     */
    public void applyProfile(DeviceProfile newProfile) {
        if (newProfile == null) {
            return;
        }
        this.profile = newProfile;
        SkinRenderer.SkinTexture keep = selected;
        removeAllViews();
        build();
        if (keep != null) {
            selected = keep;
            if (renderer != null) {
                renderer.setSkin(selected);
            }
            if (selectedName != null) {
                selectedName.setText(selected.name);
            }
        }
        paintPresets();
        paintSaved();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout content = Ui.column(activity, 0);
        int hpad = Ui.dp(activity, profile.pageSidePaddingDp(24));
        SafeInsets.pad(content, hpad, Ui.dp(activity, 20), hpad, Ui.dp(activity, 24),
                SafeInsets.SIDES | (profile.useNavigationRail() ? SafeInsets.BOTTOM : 0));

        content.addView(Ui.text(activity, "Skins", 24, theme.onBackground, true));
        TextView sub = Ui.text(activity,
                "Drag to rotate \u00B7 pinch to zoom \u00B7 tap a skin to preview it.",
                13, theme.onSurfaceVariant, false);
        sub.setLineSpacing(Ui.dp(activity, 2), 1f);
        content.addView(sub, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout split = new LinearLayout(activity);
        split.setOrientation(profile.isTwoPane()
                ? LinearLayout.HORIZONTAL : LinearLayout.VERTICAL);
        content.addView(split, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // ── the 3D stage ──────────────────────────────────────────────
        LinearLayout stage = Ui.column(activity, 0);
        stage.setBackground(Ui.rounded(activity, theme.surfaceLow, 36));
        int spad = Ui.dp(activity, 16);
        stage.setPadding(spad, spad, spad, spad);

        renderer = new SkinRenderer(activity);
        LinearLayout.LayoutParams rendererLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                Ui.dp(activity, profile.skinStageHeightDp()));
        rendererLp.gravity = Gravity.CENTER_HORIZONTAL;
        stage.addView(renderer, rendererLp);

        selectedName = Ui.text(activity, "Steve", 16, theme.onBackground, true);
        LinearLayout.LayoutParams nameLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        nameLp.topMargin = Ui.dp(activity, 10);
        nameLp.gravity = Gravity.CENTER_HORIZONTAL;
        stage.addView(selectedName, nameLp);

        TextView edit = ModeSelectView.pillButton(activity, "Edit skin",
                theme.secondaryContainer, theme.onSecondaryContainer, 20);
        LinearLayout.LayoutParams editLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44));
        editLp.gravity = Gravity.CENTER_HORIZONTAL;
        editLp.topMargin = Ui.dp(activity, 8);
        stage.addView(edit, editLp);
        edit.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                pickSkin();
            }
        });

        LinearLayout.LayoutParams stageLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        stageLp.topMargin = Ui.dp(activity, 16);
        split.addView(stage, stageLp);

        // ── the right column ──────────────────────────────────────────
        LinearLayout right = Ui.column(activity, 0);
        if (profile.isTwoPane()) {
            LinearLayout.LayoutParams rightLp = new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.1f);
            rightLp.leftMargin = Ui.dp(activity, 20);
            split.addView(right, rightLp);
        } else {
            LinearLayout.LayoutParams rightLp = Ui.linear(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            rightLp.topMargin = Ui.dp(activity, 20);
            split.addView(right, rightLp);
        }

        // Saved skins.
        right.addView(Ui.text(activity, "Saved skins", 16, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        savedRow = new LinearLayout(activity);
        savedRow.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout addCard = Ui.column(activity, 0);
        addCard.setGravity(Gravity.CENTER);
        addCard.setBackground(Ui.rounded(activity, theme.surface, 12));
        int cardPad = Ui.dp(activity, 14);
        addCard.setPadding(cardPad, cardPad, cardPad, cardPad);
        android.view.View addCircle = new android.view.View(activity);
        addCircle.setBackground(Ui.rounded(activity, theme.secondaryContainer, 19));
        addCard.addView(addCircle, new LinearLayout.LayoutParams(
                Ui.dp(activity, 38), Ui.dp(activity, 38)));
        addCard.addView(Ui.text(activity, "Add skin", 12, theme.onSurfaceVariant, false));
        addCard.addView(Ui.text(activity, "Pick a PNG file", 10, theme.onSurfaceFaint, false));
        addCard.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                pickSkin();
            }
        });
        savedRow.addView(addCard, new LinearLayout.LayoutParams(
                Ui.dp(activity, 130), Ui.dp(activity, 108)));

        HorizontalScrollView savedScroll = new HorizontalScrollView(activity);
        savedScroll.addView(savedRow, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        right.addView(savedScroll, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // Default skins.
        LinearLayout presetsHeader = Ui.row(activity, 0);
        presetsHeader.addView(Ui.text(activity, "Default skins", 16, theme.onBackground, true),
                new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        right.addView(presetsHeader, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        presetsRow = new LinearLayout(activity);
        presetsRow.setOrientation(LinearLayout.HORIZONTAL);
        HorizontalScrollView presetsScroll = new HorizontalScrollView(activity);
        presetsScroll.addView(presetsRow, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        right.addView(presetsScroll, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The sign-in banner.
        LinearLayout banner = Ui.column(activity, 0);
        banner.setBackground(Ui.rounded(activity, theme.surface, 16));
        int bpad = Ui.dp(activity, 14);
        banner.setPadding(bpad, bpad, bpad, bpad);
        banner.addView(Ui.text(activity,
                "Sign in to your Microsoft account to save and apply skins!",
                13, theme.onSurfaceVariant, false));
        right.addView(banner, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        addView(content, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        built = true;

        // Stage, saved row, presets and banner rise in sequence.
        Motion.stagger(content, 56);
    }

    public void reload() {
        if (!built) {
            return;
        }
        paintPresets();
        paintSaved();
        if (selected == null && renderer != null) {
            applyPreset(0);
        }
    }

    private void applyPreset(int index) {
        Preset preset = PRESETS[index];
        selected = decode(preset.res, preset.slim, preset.name);
        renderer.setSkin(selected);
        selectedName.setText(preset.name);
    }

    private SkinRenderer.SkinTexture decode(int res, boolean slim, String name) {
        InputStream input = null;
        try {
            input = activity.getResources().openRawResource(res);
            Bitmap bitmap = BitmapFactory.decodeStream(input);
            if (bitmap != null) {
                return new SkinRenderer.SkinTexture(bitmap, slim, name);
            }
        } catch (Exception ignored) {
            // preset missing — caller falls back
        } finally {
            if (input != null) {
                try {
                    input.close();
                } catch (Exception ignored) {
                    // stream already closed
                }
            }
        }
        return null;
    }

    private void paintPresets() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        presetsRow.removeAllViews();
        for (int i = 0; i < PRESETS.length; i++) {
            final int index = i;
            LinearLayout card = Ui.column(activity, 0);
            card.setGravity(Gravity.CENTER_HORIZONTAL);
            card.setBackground(Ui.rounded(activity, theme.surface, 22));
            int pad = Ui.dp(activity, 12);
            card.setPadding(pad, pad, pad, pad);

            SkinRenderer preview = new SkinRenderer(activity);
            preview.setSkin(decode(PRESETS[i].res, PRESETS[i].slim, PRESETS[i].name));
            card.addView(preview, new LinearLayout.LayoutParams(
                    Ui.dp(activity, 84), Ui.dp(activity, 120)));
            card.addView(Ui.text(activity, PRESETS[i].name, 12,
                    theme.onBackground, false));
            card.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    applyPreset(index);
                }
            });
            presetsRow.addView(card, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            android.view.View gap = new android.view.View(activity);
            presetsRow.addView(gap, new LinearLayout.LayoutParams(Ui.dp(activity, 12), 0));
        }
    }

    private void paintSaved() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        savedRow.removeAllViews();
        // The add card (kept at the front of the row).
        LinearLayout addCard = Ui.column(activity, 0);
        addCard.setGravity(Gravity.CENTER);
        addCard.setBackground(Ui.rounded(activity, theme.surface, 12));
        int cardPad = Ui.dp(activity, 14);
        addCard.setPadding(cardPad, cardPad, cardPad, cardPad);
        android.view.View addCircle = new android.view.View(activity);
        addCircle.setBackground(Ui.rounded(activity, theme.secondaryContainer, 19));
        addCard.addView(addCircle, new LinearLayout.LayoutParams(
                Ui.dp(activity, 38), Ui.dp(activity, 38)));
        addCard.addView(Ui.text(activity, "Add skin", 12, theme.onSurfaceVariant, false));
        addCard.addView(Ui.text(activity, "Pick a PNG file", 10, theme.onSurfaceFaint, false));
        addCard.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                pickSkin();
            }
        });
        savedRow.addView(addCard, new LinearLayout.LayoutParams(
                Ui.dp(activity, 130), Ui.dp(activity, 108)));
    }

    private void pickSkin() {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("image/png");
        activity.startActivityForResult(intent, PICK_SKIN);
    }

    /** Host forwards the picked skin here. */
    public void onSkinPicked(Intent data) {
        if (data == null || data.getData() == null) {
            return;
        }
        try {
            InputStream input = activity.getContentResolver().openInputStream(data.getData());
            Bitmap bitmap = BitmapFactory.decodeStream(input);
            if (bitmap != null) {
                selected = new SkinRenderer.SkinTexture(bitmap, false, "Picked skin");
                saved.add(0, selected);
                renderer.setSkin(selected);
                selectedName.setText("Picked skin");
            }
            if (input != null) {
                input.close();
            }
        } catch (Exception e) {
            selectedName.setText("Could not read the skin");
        }
    }
}
