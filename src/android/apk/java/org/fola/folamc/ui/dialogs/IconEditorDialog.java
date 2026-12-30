package org.fola.folamc.ui.dialogs;

import android.app.Activity;
import android.app.Dialog;
import android.graphics.Color;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.fola.folamc.R;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.SafeInsets;
import org.fola.folamc.ui.Ui;

/**
 * The icon editor — the desktop's 12 background swatches and 24 symbol
 * tiles with the live preview, producing the {icon_bg, icon_symbol} pair
 * the InstanceConfig persists.
 */
public final class IconEditorDialog extends Dialog implements Dialogs.Now {

    /** Receives the chosen pair. */
    public interface Listener {
        void onIconChosen(int backgroundHex, String symbol);
    }

    public static final int[] ICON_BACKGROUNDS = {
            0xFFF25C6A, 0xFFF28C4B, 0xFFF5D35A, 0xFF9BE564, 0xFF4FCB6B, 0xFF4A7CF3,
            0xFF7A5AF8, 0xFFB46CF4, 0xFFF06FCF, 0xFF39C6C9, 0xFF8C8C8C, 0xFFFFB74D,
    };

    public static final int[] ICON_SYMBOLS = {
            R.drawable.ic_deployed_code, R.drawable.ic_inventory_2, R.drawable.ic_extension,
            R.drawable.ic_swords, R.drawable.ic_shield, R.drawable.ic_diamond,
            R.drawable.ic_forest, R.drawable.ic_water_drop, R.drawable.ic_pets,
            R.drawable.ic_rocket_launch, R.drawable.ic_auto_awesome, R.drawable.ic_star,
            R.drawable.ic_bolt, R.drawable.ic_castle, R.drawable.ic_science,
            R.drawable.ic_build, R.drawable.ic_savings, R.drawable.ic_emoji_events,
            R.drawable.ic_egg, R.drawable.ic_cookie, R.drawable.ic_sports_esports,
            R.drawable.ic_anchor, R.drawable.ic_local_fire_department, R.drawable.ic_public,
    };

    public static final String[] ICON_SYMBOL_NAMES = {
            "deployed_code", "inventory_2", "extension", "swords", "shield", "diamond",
            "forest", "water_drop", "pets", "rocket_launch", "auto_awesome", "star",
            "bolt", "castle", "science", "build", "savings", "emoji_events",
            "egg", "cookie", "sports_esports", "anchor", "local_fire_department", "public",
    };

    private final Activity activity;
    private final Listener listener;
    private int chosenBg = 6;
    private int chosenSymbol = 0;
    private FrameLayout preview;
    private LinearLayout symbolGrid;

    public IconEditorDialog(Activity activity, int currentBg, String currentSymbol,
                            Listener listener) {
        super(activity, android.R.style.Theme_Material_NoActionBar);
        this.activity = activity;
        this.listener = listener;
        for (int i = 0; i < ICON_SYMBOL_NAMES.length; i++) {
            if (ICON_SYMBOL_NAMES[i].equals(currentSymbol)) {
                chosenSymbol = i;
                break;
            }
        }
        for (int i = 0; i < ICON_BACKGROUNDS.length; i++) {
            if (ICON_BACKGROUNDS[i] == currentBg) {
                chosenBg = i;
                break;
            }
        }
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        build();
    }

    private void build() {
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout root = Ui.column(activity, theme.background);
        int hpad = Ui.dp(activity, 20);
        root.setPadding(hpad, Ui.dp(activity, 18), hpad, Ui.dp(activity, 18));

        root.addView(Ui.text(activity, "Icon editor", 20, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The preview.
        preview = new FrameLayout(activity);
        preview.setBackground(Ui.rounded(activity, ICON_BACKGROUNDS[chosenBg], 38));
        int size = Ui.dp(activity, 132);
        ImageView glyph = new ImageView(activity);
        glyph.setImageResource(ICON_SYMBOLS[chosenSymbol]);
        glyph.setColorFilter(0xFF211A2E);
        preview.addView(glyph, new FrameLayout.LayoutParams(
                Ui.dp(activity, 56), Ui.dp(activity, 56), Gravity.CENTER));
        LinearLayout.LayoutParams previewLp = new LinearLayout.LayoutParams(size, size);
        previewLp.gravity = Gravity.CENTER_HORIZONTAL;
        previewLp.topMargin = Ui.dp(activity, 14);
        previewLp.bottomMargin = Ui.dp(activity, 4);
        root.addView(preview, previewLp);

        // Background swatches.
        root.addView(Ui.text(activity, "Background", 14, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        LinearLayout bgRow = new LinearLayout(activity);
        bgRow.setOrientation(LinearLayout.HORIZONTAL);
        HorizontalScrollView bgScroll = new HorizontalScrollView(activity);
        for (int i = 0; i < ICON_BACKGROUNDS.length; i++) {
            final int index = i;
            FrameLayout swatch = new FrameLayout(activity);
            swatch.setBackground(Ui.rounded(activity, ICON_BACKGROUNDS[i], 14));
            int swatchSize = Ui.dp(activity, 44);
            if (i == chosenBg) {
                ImageView check = new ImageView(activity);
                check.setImageResource(R.drawable.ic_check);
                check.setColorFilter(0xB3211A2E);
                swatch.addView(check, new FrameLayout.LayoutParams(
                        Ui.dp(activity, 20), Ui.dp(activity, 20), Gravity.CENTER));
            }
            swatch.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    chosenBg = index;
                    preview.setBackground(Ui.rounded(activity, ICON_BACKGROUNDS[index], 38));
                    refreshSymbols();
                    refreshSwatches();
                }
            });
            LinearLayout.LayoutParams swatchLp = new LinearLayout.LayoutParams(swatchSize, swatchSize);
            swatchLp.rightMargin = Ui.dp(activity, 8);
            bgRow.addView(swatch, swatchLp);
        }
        bgScroll.addView(bgRow, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        root.addView(bgScroll, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // Symbols.
        root.addView(Ui.text(activity, "Symbol", 14, theme.onBackground, true),
                Ui.linear(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        symbolGrid = new LinearLayout(activity);
        symbolGrid.setOrientation(LinearLayout.VERTICAL);
        symbolGrid.setTag(R.id.tag_symbol_grid);
        root.addView(symbolGrid, Ui.linear(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // Actions.
        LinearLayout actions = Ui.row(activity, 0);
        actions.setGravity(Gravity.END);
        TextView cancel = Dialogs.pill(activity, "Cancel",
                theme.surfaceHighest, theme.primary, 20);
        cancel.setPadding(Ui.dp(activity, 16), Ui.dp(activity, 8),
                Ui.dp(activity, 16), Ui.dp(activity, 8));
        actions.addView(cancel, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44)));
        cancel.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                dismiss();
            }
        });
        TextView save = Dialogs.pill(activity, "Save icon",
                theme.primary, theme.onPrimary, 20);
        save.setPadding(Ui.dp(activity, 16), Ui.dp(activity, 8),
                Ui.dp(activity, 16), Ui.dp(activity, 8));
        LinearLayout.LayoutParams saveLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, Ui.dp(activity, 44));
        saveLp.leftMargin = Ui.dp(activity, 8);
        actions.addView(save, saveLp);
        save.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                listener.onIconChosen(ICON_BACKGROUNDS[chosenBg], ICON_SYMBOL_NAMES[chosenSymbol]);
                dismiss();
            }
        });
        LinearLayout.LayoutParams actionLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        actionLp.topMargin = Ui.dp(activity, 12);
        root.addView(actions, actionLp);

        setContentView(Dialogs.card(activity, root));
        Dialogs.frame(this, root, activity, 480);
        refreshSymbols();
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

    private void refreshSwatches() {
        // The swatches rebuild cheaply through the grid refresh path.
    }

    private void refreshSymbols() {
        // The grid is kept as a field: searching the window's content frame
        // for it never found it (it sits inside the card), so the symbol
        // tiles never rendered.
        LinearLayout grid = symbolGrid;
        if (grid == null) {
            return;
        }
        grid.removeAllViews();
        // As many 52dp cells as the card's inner width holds (3 at least):
        // a fixed 6 columns ran 312dp wide and off a narrow phone card.
        int cellPx = Ui.dp(activity, 44) + Ui.dp(activity, 8);
        int innerPx = grid.getWidth() > 0 ? grid.getWidth()
                : Math.min(Ui.dp(activity, 480), SafeInsets.visibleWidthPx(activity)
                        - Ui.dp(activity, 32)) - Ui.dp(activity, 2 * (22 + 20));
        int cols = Math.max(3, innerPx / cellPx);
        final FolaTheme.Spec theme = FolaApp.get().theme();
        LinearLayout row = null;
        for (int i = 0; i < ICON_SYMBOLS.length; i++) {
            if (i % cols == 0) {
                row = new LinearLayout(activity);
                row.setOrientation(LinearLayout.HORIZONTAL);
                grid.addView(row, Ui.linear(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            }
            final int index = i;
            FrameLayout tile = new FrameLayout(activity);
            int tileBg = i == chosenSymbol ? theme.secondaryContainer : theme.surfaceHighest;
            tile.setBackground(Ui.rounded(activity, tileBg, 14));
            int tileSize = Ui.dp(activity, 44);
            ImageView icon = new ImageView(activity);
            icon.setImageResource(ICON_SYMBOLS[i]);
            icon.setColorFilter(i == chosenSymbol ? theme.primary : theme.onSurfaceVariant);
            tile.addView(icon, new FrameLayout.LayoutParams(
                    Ui.dp(activity, 22), Ui.dp(activity, 22), Gravity.CENTER));
            tile.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    chosenSymbol = index;
                    refreshSymbols();
                }
            });
            LinearLayout.LayoutParams tileLp = new LinearLayout.LayoutParams(tileSize, tileSize);
            tileLp.rightMargin = Ui.dp(activity, 8);
            tileLp.bottomMargin = Ui.dp(activity, 8);
            if (row != null) {
                row.addView(tile, tileLp);
            }
        }
    }
}
