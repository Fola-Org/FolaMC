package org.fola.folamc.ui;

import android.content.res.Configuration;
import android.content.res.Resources;

/**
 * The size-by-device rule — requirement #3 of the port.
 *
 * The desktop launcher is one 1100x720 window; the Android UI instead
 * adapts to the glass it runs on:
 *
 * - phone (sw < 600dp): bottom navigation bar, single-pane screens,
 *   stacked dialogs, vertical splits, 2-column grids;
 * - tablet (600dp <= sw < 840dp): navigation rail + two-pane layouts
 *   where the desktop has them (mode select, settings master-detail) and
 *   a 3-or-4-column instance grid that fits beside the rail;
 * - extended (sw >= 840dp): wider rail + roomier padding and content
 *   columns capped at 720dp;
 * - landscape phones keep the bottom bar (thumb reach beats width).
 *
 * The profile is re-derived on every configuration change (rotation,
 * foldables, multi-window), so the UI re-flows live.
 */
public final class DeviceProfile {

    public static final int BREAKPOINT_TABLET_DP = 600;
    public static final int BREAKPOINT_EXTENDED_DP = 840;

    public final int smallestWidthDp;
    public final int widthDp;
    public final int heightDp;
    public final boolean tablet;
    public final boolean extended;
    public final boolean landscape;

    private DeviceProfile(Resources res) {
        Configuration configuration = res == null ? null : res.getConfiguration();
        if (configuration == null) {
            this.smallestWidthDp = 0;
            this.widthDp = 0;
            this.heightDp = 0;
            this.tablet = false;
            this.extended = false;
            this.landscape = false;
            return;
        }
        this.smallestWidthDp = configuration.smallestScreenWidthDp;
        this.widthDp = configuration.screenWidthDp;
        this.heightDp = configuration.screenHeightDp;
        this.tablet = smallestWidthDp >= BREAKPOINT_TABLET_DP;
        this.extended = smallestWidthDp >= BREAKPOINT_EXTENDED_DP;
        this.landscape = widthDp > heightDp;
    }

    public static DeviceProfile of(Resources res) {
        return new DeviceProfile(res);
    }

    /** Compact phone (sw < 600dp): bottom bar, single pane, 2 columns. */
    public boolean isCompact() {
        return !tablet;
    }

    /** Medium tablet (600dp <= sw < 840dp). */
    public boolean isMedium() {
        return tablet && !extended;
    }

    /** True when a wide screen warrants a left rail instead of a bottom bar. */
    public boolean useNavigationRail() {
        return tablet;
    }

    /** True when two content panes fit (settings master-detail, mode select). */
    public boolean isTwoPane() {
        return tablet || (landscape && widthDp >= BREAKPOINT_TABLET_DP);
    }

    /** The navigation rail width (dp): 88 on tablets, 96 on extended. */
    public int navigationRailWidthDp() {
        return extended ? 96 : 88;
    }

    /** The width available beside the rail (dp), at least 0. */
    public int contentPaneWidthDp() {
        int pane = widthDp - (useNavigationRail() ? navigationRailWidthDp() : 0);
        return Math.max(0, pane);
    }

    /** Top bar height (dp): expanded screens get a roomier bar. */
    public int topbarHeightDp() {
        return extended ? 64 : 56;
    }

    /** Top bar horizontal padding (dp). */
    public int topbarHorizontalPaddingDp() {
        return extended ? 24 : 16;
    }

    /** Edge margin for anchored popups (dp). */
    public int popupMarginDp() {
        return extended ? 24 : tablet ? 16 : 12;
    }

    /** The account dropdown width (dp). */
    public int accountMenuWidthDp() {
        return extended ? 360 : tablet ? 320 : 300;
    }

    /** Settings master-detail navigation pane width (dp). */
    public int settingsNavWidthDp() {
        return extended ? 320 : 300;
    }

    /** Settings section horizontal padding (dp). */
    public int settingsSectionPaddingDp() {
        return extended ? 28 : tablet ? 22 : 20;
    }

    /** The page horizontal padding (dp) before centering the content column. */
    public int pagePaddingDp() {
        return extended ? 32 : 24;
    }

    /** Side padding for pages hosted beside the shell's rail. */
    public int pageSidePaddingDp(int baseDp) {
        return centeredInset(contentPaneWidthDp(), baseDp);
    }

    /** Side padding for full-screen pages/layers (no rail beside them). */
    public int screenSidePaddingDp(int baseDp) {
        return centeredInset(widthDp, baseDp);
    }

    private int centeredInset(int availableDp, int baseDp) {
        int max = contentMaxWidthDp();
        if (max <= 0 || availableDp <= 0) {
            return baseDp;
        }
        int centered = (availableDp - max) / 2;
        return Math.max(baseDp, centered);
    }

    /** The max content width (dp) for reading panes on glass screens. */
    public int contentMaxWidthDp() {
        if (extended) {
            return 720;
        }
        if (tablet) {
            return 600;
        }
        return 0;
    }

    /** Popup menu width (dp): the base grows one step by breakpoint. */
    public int menuWidthDp(int baseDp) {
        int grown = baseDp + (extended ? 40 : tablet ? 20 : 0);
        int max = widthDp - 32;
        if (max <= 0) {
            return grown;
        }
        return Math.min(grown, max);
    }

    /** Instances tile grid columns: 2 phone, 3 medium, 4 wide/extended. */
    public int instanceGridColumns() {
        if (!tablet) {
            return 2;
        }
        if (extended) {
            return 4;
        }
        int pane = contentPaneWidthDp();
        if (pane >= 900) {
            return 4;
        }
        if (pane >= 620) {
            return 3;
        }
        return 2;
    }

    /** Gap between instance tiles (dp). */
    public int gridGapDp() {
        return tablet ? 14 : 10;
    }

    /** Home "Your instances" card edge size (dp). */
    public int homeCardSizeDp() {
        return extended ? 220 : tablet ? 208 : 196;
    }

    /** Placeholder card width (dp). */
    public int placeholderCardWidthDp() {
        return extended ? 420 : tablet ? 360 : 300;
    }

    /** Skin stage height (dp). */
    public int skinStageHeightDp() {
        return extended ? 380 : tablet ? 340 : 320;
    }

    /** The login card width (dp): 560 (620 extended) clamped to the glass. */
    public int loginCardWidthDp() {
        int cap = extended ? 620 : 560;
        int available = widthDp > 0 ? widthDp - 32 : cap;
        return Math.max(0, Math.min(cap, available));
    }

    /** Storage-gate card width (dp); 0 fills the glass on phones. */
    public int gateCardWidthDp() {
        return extended ? 640 : tablet ? 560 : 0;
    }

    /** Storage-gate outer margin (dp). */
    public int gateMarginDp() {
        return extended ? 40 : tablet ? 32 : 28;
    }

    @Override
    public String toString() {
        return (extended ? "extended" : tablet ? "tablet" : "phone")
                + " sw" + smallestWidthDp + " " + widthDp + "x" + heightDp
                + (landscape ? " landscape" : " portrait");
    }
}
