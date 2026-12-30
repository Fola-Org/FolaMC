package org.fola.folamc.ui;

import android.graphics.Color;

/**
 * The launcher's Material 3 token set - the Android voice of the same
 * design language the desktop launcher paints with gpui-kit-material.
 *
 * The default scheme is the M3 baseline exactly as m3.material.io
 * publishes it: the purple-blue seed (#6750A4 light / #D0BCFF dark)
 * with its neutral surface-container ramp (#1C1B1F / #211F26 /
 * #2B2930 / #36343B) - "Baseline" is one of the 20 pickable palettes,
 * the fresh-install default, and the rotation base for the rest. The
 * 20 theme palettes are hue rotations of the baseline (the name
 * persisted to settings.json is the one the desktop resolves exactly -
 * the preview here is the mobile approximation of it).
 */
public final class FolaTheme {

    /** One resolved theme: every color the UI needs, in one object. */
    public static final class Spec {
        public final int background;
        public final int surface;
        public final int surfaceLow;
        public final int surfaceHigh;
        public final int surfaceHighest;
        public final int onBackground;
        public final int onSurfaceVariant;
        public final int onSurfaceFaint;
        public final int outlineVariant;
        public final int primary;
        public final int onPrimary;
        public final int primaryContainer;
        public final int onPrimaryContainer;
        public final int secondaryContainer;
        public final int onSecondaryContainer;
        public final int tertiaryContainer;
        public final int onTertiaryContainer;
        public final int error;
        public final int errorContainer;
        public final int onErrorContainer;
        public final int scrim;

        Spec(int background, int surface, int surfaceLow, int surfaceHigh,
             int surfaceHighest, int onBackground, int onSurfaceVariant,
             int onSurfaceFaint, int outlineVariant, int primary, int onPrimary,
             int primaryContainer, int onPrimaryContainer, int secondaryContainer,
             int onSecondaryContainer, int tertiaryContainer, int onTertiaryContainer,
             int error, int errorContainer, int onErrorContainer) {
            this.background = background;
            this.surface = surface;
            this.surfaceLow = surfaceLow;
            this.surfaceHigh = surfaceHigh;
            this.surfaceHighest = surfaceHighest;
            this.onBackground = onBackground;
            this.onSurfaceVariant = onSurfaceVariant;
            this.onSurfaceFaint = onSurfaceFaint;
            this.outlineVariant = outlineVariant;
            this.primary = primary;
            this.onPrimary = onPrimary;
            this.primaryContainer = primaryContainer;
            this.onPrimaryContainer = onPrimaryContainer;
            this.secondaryContainer = secondaryContainer;
            this.onSecondaryContainer = onSecondaryContainer;
            this.tertiaryContainer = tertiaryContainer;
            this.onTertiaryContainer = onTertiaryContainer;
            this.error = error;
            this.errorContainer = errorContainer;
            this.onErrorContainer = onErrorContainer;
            this.scrim = 0xB3000000;
        }
    }

    /** The Microsoft-purple login CTA. */
    public static final int MS_PURPLE_CTA = 0xFF5B5FC7;
    public static final int MS_PURPLE_LIGHT = 0xFFCFC6FF;
    public static final int MS_PURPLE_INK = 0xFF2B1C7B;
    public static final int MS_PURPLE_DECO = 0xFF7A5AF8;
    public static final int MS_PURPLE_TINT = 0xFFB69CFF;

    /** Account status dots (Ready / Need refresh / Offline). */
    public static final int STATUS_READY = 0xFF4ADE80;
    public static final int STATUS_REFRESH = 0xFFF5C542;
    public static final int STATUS_OFFLINE = 0xFF9CA3AF;

    /**
     * The M3 baseline dark scheme (mode "dark" - the launcher default),
     * token-for-token the values m3.material.io's baseline publishes:
     * surface #1C1B1F, containers #211F26/#2B2930/#36343B, primary
     * #D0BCFF on #381E72, on-surface #E6E1E5, outline #938F99.
     */
    public static Spec dark() {
        return new Spec(
                0xFF1C1B1F, 0xFF211F26, 0xFF2B2930, 0xFF36343B, 0xFF36343B,
                0xFFE6E1E5, 0xFFCAC4D0, 0xFF938F99, 0xFF49454F,
                0xFFD0BCFF, 0xFF381E72, 0xFF4F378B, 0xFFEADDFF,
                0xFF4A4458, 0xFFE8DEF8,
                0xFF633B48, 0xFFFFD8E4,
                0xFFF2B8B5, 0xFF8C1D18, 0xFFF9DEDC);
    }

    /**
     * The M3 baseline light scheme (mode "light"): primary #6750A4 on
     * white, surface #FEF7FF, containers #F3EDF7/#ECE6F0/#E6E0E9,
     * on-surface #1D1B20, on-surface-variant #49454F.
     */
    public static Spec light() {
        return new Spec(
                0xFFFEF7FF, 0xFFF3EDF7, 0xFFECE6F0, 0xFFE6E0E9, 0xFFE6E0E9,
                0xFF1D1B20, 0xFF49454F, 0xFF79747E, 0xFFCAC4D0,
                0xFF6750A4, 0xFFFFFFFF, 0xFFEADDFF, 0xFF21005D,
                0xFFE8DEF8, 0xFF1D192B,
                0xFFFFD8E4, 0xFF31111D,
                0xFFB3261E, 0xFFF9DEDC, 0xFF410E0B);
    }

    // ------------------------------------------------------------------
    // Sage ivory / Forest — the green palettes, sampled from the desktop.
    //
    // The kit generates a theme by feeding its seed through the whole
    // Material scheme, so EVERY surface carries the olive cast — the
    // desktop in these palettes paints dark green-black backgrounds
    // (#12140F), olive chrome (#1A1D16), olive cards (#1E211A) and a
    // sage-lime primary (#B8D789) with dark ink. The old approximation
    // hue-rotated only the accents and kept the neutral-purple surfaces,
    // which is why the port "looked nothing like" the desktop.
    //
    // Hex values are the desktop recording's dominant region colors
    // (video 2026-12-23, scenes 1/7), rounded to clean tokens.
    // ------------------------------------------------------------------

    /** Sage ivory, dark — the video-matched green scheme. */
    public static Spec sageDark() {
        return new Spec(
                0xFF12140F, 0xFF1A1D16, 0xFF1E211A, 0xFF23271E, 0xFF2E3325,
                0xFFE3E6DA, 0xFF9AA898, 0xFF6E7A66, 0xFF3A4030,
                0xFFB8D789, 0xFF1A2114, 0xFF3D4527, 0xFFC9DD9A,
                0xFF3E4A2A, 0xFFDCE8C8,
                0xFF2A3220, 0xFFD4E8B0,
                0xFFF2B8B5, 0xFF6E2A1C, 0xFFF9DEDC);
    }

    /** Sage ivory, light — the same hue family on light surfaces. */
    public static Spec sageLight() {
        return new Spec(
                0xFFF5F7EC, 0xFFF5F7EC, 0xFFEFF2E3, 0xFFE9ECDB, 0xFFE3E7D3,
                0xFF1A1D14, 0xFF55604C, 0xFF7C8570, 0xFFC4C9B2,
                0xFF4E6B1F, 0xFFFFFFFF, 0xFFDCE8C0, 0xFF1F2A10,
                0xFFE0E6CE, 0xFF2A3220,
                0xFFD5DCC0, 0xFF232A16,
                0xFFB3261E, 0xFFF9DEDC, 0xFF410E0B);
    }

    /** Rotate every chromatic token of a spec by {@code degrees}. */
    private static Spec rotateSpec(Spec base, float degrees) {
        return new Spec(
                rotateHue(base.background, degrees),
                rotateHue(base.surface, degrees),
                rotateHue(base.surfaceLow, degrees),
                rotateHue(base.surfaceHigh, degrees),
                rotateHue(base.surfaceHighest, degrees),
                base.onBackground, base.onSurfaceVariant, base.onSurfaceFaint,
                rotateHue(base.outlineVariant, degrees),
                rotateHue(base.primary, degrees), base.onPrimary,
                rotateHue(base.primaryContainer, degrees),
                rotateHue(base.onPrimaryContainer, degrees),
                rotateHue(base.secondaryContainer, degrees),
                rotateHue(base.onSecondaryContainer, degrees),
                rotateHue(base.tertiaryContainer, degrees),
                rotateHue(base.onTertiaryContainer, degrees),
                base.error, base.errorContainer, base.onErrorContainer);
    }

    /** The desktop's THEME_CHOICES, in order. */
    public static final String[] THEME_NAMES = {
            "Autumn", "Baseline", "Brown beige", "Content", "Desert",
            "Expressive", "Fidelity", "Forest", "Fruit salad", "High contrast",
            "Monochrome", "Neutral", "Ocean", "Rainbow", "Sage ivory",
            "Spring", "Summer", "Sunset", "Teal caramel", "Vibrant",
    };

    /** Seed hues for the palettes (degrees); Baseline is the purple. */
    private static final float[] THEME_HUES = {
            20, 276, 30, 276, 40,
            276, 276, 130, 110, 276,
            276, 276, 210, 330, 100,
            90, 50, 15, 175, 300,
    };

    /** The settings-page label as the theme id stored in settings.json. */
    public static String settingsLabelToThemeId(String label) {
        String low = label == null ? "" : label.trim().toLowerCase();
        if (low.equals("high contrast")) {
            return "high_contrast";
        }
        if (low.equals("brown beige")) {
            return "brown_beige";
        }
        if (low.equals("fruit salad")) {
            return "fruit_salad";
        }
        if (low.equals("sage ivory")) {
            return "sage_ivory";
        }
        if (low.equals("teal caramel")) {
            return "teal_caramel";
        }
        return low.replace(' ', '_');
    }

    /** Resolve a theme id ("baseline", "ocean", ...) to a live spec. */
    public static Spec specOf(String themeId, String mode, String contrast) {
        boolean lightMode = "light".equals(mode);
        // The desktop writes the label lowercased ("sage ivory"), the
        // core's default and this port write the snake_case id
        // ("sage_ivory") — normalize both spellings before matching.
        String id = themeId == null ? ""
                : themeId.trim().toLowerCase().replace(' ', '_');
        if ("sage_ivory".equals(id)) {
            return lightMode ? sageLight() : sageDark();
        }
        if ("forest".equals(id)) {
            // Forest: the sage family walked ~35° deeper into green.
            return rotateSpec(lightMode ? sageLight() : sageDark(), 35f);
        }
        Spec base = lightMode ? light() : dark();
        if (id.isEmpty() || id.equals("baseline")) {
            return base;
        }
        int index = -1;
        for (int i = 0; i < THEME_NAMES.length; i++) {
            if (settingsLabelToThemeId(THEME_NAMES[i]).equals(id)) {
                index = i;
                break;
            }
        }
        if (index < 0) {
            return base;
        }
        float hue = THEME_HUES[index];
        int primary = rotateHue(base.primary, hue - 276f);
        int primaryContainer = rotateHue(base.primaryContainer, hue - 276f);
        int secondaryContainer = rotateHue(base.secondaryContainer, hue - 276f);
        int tertiaryContainer = rotateHue(base.tertiaryContainer, hue - 276f);
        return new Spec(
                base.background, base.surface, base.surfaceLow, base.surfaceHigh,
                base.surfaceHighest, base.onBackground, base.onSurfaceVariant,
                base.onSurfaceFaint, base.outlineVariant,
                primary, base.onPrimary, primaryContainer, base.onPrimaryContainer,
                secondaryContainer, base.onSecondaryContainer,
                tertiaryContainer, base.onTertiaryContainer,
                base.error, base.errorContainer, base.onErrorContainer);
    }

    /** Shift a color's hue by degrees, keeping S and L. */
    public static int rotateHue(int color, float degrees) {
        float[] hsv = new float[3];
        Color.colorToHSV(color, hsv);
        hsv[0] = (hsv[0] + degrees + 360f) % 360f;
        return Color.HSVToColor(hsv);
    }

    /** Blend two opaque colors (t = 0 keeps a, t = 1 is b). */
    public static int mix(int a, int b, float t) {
        int alpha = (int) (((a >>> 24) & 0xFF) + (((b >>> 24) & 0xFF) - ((a >>> 24) & 0xFF)) * t);
        int red = (int) (((a >>> 16) & 0xFF) + (((b >>> 16) & 0xFF) - ((a >>> 16) & 0xFF)) * t);
        int green = (int) (((a >>> 8) & 0xFF) + (((b >>> 8) & 0xFF) - ((a >>> 8) & 0xFF)) * t);
        int blue = (int) ((a & 0xFF) + ((b & 0xFF) - (a & 0xFF)) * t);
        return (alpha << 24) | (red << 16) | (green << 8) | blue;
    }

    /** Parse "#RRGGBB" (from instance icon_bg) into an ARGB int. */
    public static int parseHex(String hex, int fallback) {
        if (hex == null) {
            return fallback;
        }
        try {
            String h = hex.startsWith("#") ? hex.substring(1) : hex;
            if (h.length() == 6) {
                return 0xFF000000 | Integer.parseInt(h, 16);
            }
            if (h.length() == 8) {
                return (int) Long.parseLong(h, 16);
            }
        } catch (NumberFormatException ignored) {
            // fall through to the fallback
        }
        return fallback;
    }

    private FolaTheme() {
    }
}
