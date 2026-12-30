package org.fola.folamc.ui;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

/**
 * The UI toolkit: dp/sp conversion, Material surfaces (pill / card / row /
 * field backgrounds with ripples), the type scale, icon tinting, and
 * layout shorthand. Everything is programmatic — the app stays
 * framework-only (no AndroidX, no layout XML), the constraint the P0
 * shell set.
 *
 * <p>The dp/sp scale is pinned to the launcher's <b>target DPI: HDPI 240
 * (density 1.5)</b> — the design density the desktop window's layout
 * maps onto (its px values convert to dp, which at 240dpi are 1.5×px).
 * Every device renders the same absolute px sizes (a 24dp gutter is
 * 36px everywhere), so the UI keeps one fixed, desktop-like scale
 * instead of re-flowing per device density; DeviceProfile still reads
 * the system dp for the phone/tablet/extended layout decisions.
 *
 * <p>Text follows the same canvas: {@link #sp} is the pinned density
 * times the user's font scale (clamped), never the device's scaled
 * density — a box laid out at 1.5 px/dp cannot hold glyphs sized at
 * the device's own 2–3× density. Size every TextView through
 * {@link #text} or {@link #size}.
 */
public final class Ui {

    private Ui() {
    }

    // ---------------------------------------------------------------- units

    /** The target DPI: HDPI 240 — the launcher's design density. */
    public static final int TARGET_DENSITY_DPI = 240;

    /** The target density scale: 240 / 160 = 1.5. */
    public static final float TARGET_DENSITY = 1.5f;

    /** The font scale the user may ask for before the pinned boxes win:
     *  the type keeps its shape at 0.85–1.3×, and clamps beyond. */
    private static final float FONT_SCALE_MIN = 0.85f;
    private static final float FONT_SCALE_MAX = 1.3f;

    /** The user's font scale, clamped to the range the boxes survive. */
    private static float fontScale(Context c) {
        Configuration configuration = c.getResources().getConfiguration();
        float scale = configuration == null ? 1f : configuration.fontScale;
        if (scale <= 0f || Float.isNaN(scale)) {
            scale = 1f;
        }
        return Math.max(FONT_SCALE_MIN, Math.min(FONT_SCALE_MAX, scale));
    }

    /**
     * The metrics every dp/sp conversion uses: a copy of the display
     * metrics with the density pinned to the 240dpi target (density 1.5).
     */
    private static android.util.DisplayMetrics pinnedMetrics(Context c) {
        android.util.DisplayMetrics metrics =
                new android.util.DisplayMetrics();
        metrics.density = TARGET_DENSITY;
        metrics.scaledDensity = TARGET_DENSITY;
        metrics.densityDpi = TARGET_DENSITY_DPI;
        metrics.widthPixels = c.getResources().getDisplayMetrics().widthPixels;
        metrics.heightPixels = c.getResources().getDisplayMetrics().heightPixels;
        return metrics;
    }

    public static int dp(Context c, int d) {
        return (int) TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, d, pinnedMetrics(c));
    }

    /**
     * The one text-size source: pinned density × the (clamped) user font
     * scale, in px. {@link #text} and {@link #size} feed it to
     * setTextSize(COMPLEX_UNIT_PX) — the SP unit would multiply by the
     * device's scaledDensity again and blow the type out of its boxes.
     */
    public static float sp(Context c, int s) {
        return s * TARGET_DENSITY * fontScale(c);
    }

    /**
     * A wanted width in dp clamped to the window (in px) less
     * {@code marginDp} on either side — the clamp for cards that mix a
     * dp size with the real glass, so they can never run off it.
     */
    public static int fitWidthPx(Context c, int wantedDp, int marginDp) {
        int available = SafeInsets.visibleWidthPx(c) - dp(c, marginDp * 2);
        return Math.min(dp(c, wantedDp), Math.max(0, available));
    }

    /**
     * The x (window px) a popup of {@code popupWidthPx} should use to
     * hang off {@code anchor} on its right, kept {@code marginPx} inside
     * the screen on both sides — a menu must never lose its right edge.
     */
    public static int clampPopupX(View anchor, int popupWidthPx, int marginPx) {
        int[] pos = new int[2];
        anchor.getLocationInWindow(pos);
        int screen = anchor.getResources().getDisplayMetrics().widthPixels;
        int wanted = pos[0] + anchor.getWidth() - popupWidthPx;
        int low = marginPx;
        int high = Math.max(low, screen - marginPx - popupWidthPx);
        return Math.max(low, Math.min(high, wanted));
    }

    /** Single line, ellipsized at the end — titles that share a row. */
    public static void ellipsis(TextView text) {
        text.setSingleLine(true);
        text.setEllipsize(android.text.TextUtils.TruncateAt.END);
    }

    /** At most {@code n} lines, ellipsized at the end — body copy in a box. */
    public static void lines(TextView text, int n) {
        text.setMaxLines(n);
        text.setEllipsize(android.text.TextUtils.TruncateAt.END);
    }

    /** A chip row that scrolls sideways (no scrollbars) instead of
     *  overflowing its card; the chips keep their natural sizes. */
    public static android.widget.HorizontalScrollView chipsScroll(Context c, View row) {
        android.widget.HorizontalScrollView scroll = new android.widget.HorizontalScrollView(c);
        scroll.setHorizontalScrollBarEnabled(false);
        scroll.addView(row, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return scroll;
    }

    /** Clip a view to its rounded outline (the dialog card's corners). */
    public static void clipRounded(final View view, final int radiusPx) {
        view.setOutlineProvider(new android.view.ViewOutlineProvider() {
            @Override
            public void getOutline(View v, android.graphics.Outline outline) {
                // A pill (radius ≥ half the side) would otherwise reject.
                float radius = Math.min(radiusPx, Math.min(v.getWidth(), v.getHeight()) / 2f);
                outline.setRoundRect(0, 0, v.getWidth(), v.getHeight(), radius);
            }
        });
        view.setClipToOutline(true);
    }

    // ------------------------------------------------- spacing + radii scale
    // src/lib/gui/tokens.rs: SP_1..SP_6 = 4, 8, 12, 16, 18, 24 rem;
    // R_CHIP = 8, R_ROW = 14, R_CARD = 20.

    public static final int[] SPACING = {4, 8, 12, 16, 18, 24};

    public static final int R_CHIP = 8;
    public static final int R_ROW = 14;
    public static final int R_CARD = 20;

    // ------------------------------------------------------------ drawables

    /** A rounded solid (no ripple) — static surfaces. */
    public static GradientDrawable rounded(Context c, int color, int radiusDp) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(c, radiusDp));
        return d;
    }

    /** A rounded solid with per-corner radii (dp) — segmented strips. */
    public static GradientDrawable roundedCorners(Context c, int color,
                                                  int tlDp, int trDp,
                                                  int brDp, int blDp) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        float r = dp(c, 1);
        d.setCornerRadii(new float[]{
                tlDp * r, tlDp * r, trDp * r, trDp * r,
                brDp * r, brDp * r, blDp * r, blDp * r});
        return d;
    }

    /** Ripple on a rounded solid — every touch target. */
    public static RippleDrawable ripple(Context c, int baseColor, int radiusDp) {
        GradientDrawable content = new GradientDrawable();
        content.setColor(baseColor);
        content.setCornerRadius(dp(c, radiusDp));
        GradientDrawable mask = new GradientDrawable();
        mask.setColor(Color.WHITE);
        mask.setCornerRadius(dp(c, radiusDp));
        return new RippleDrawable(
                ColorStateList.valueOf(0x33FFFFFF), content, mask);
    }

    /** Ripple on a stroked field — the outlined TextField look. */
    public static RippleDrawable outlinedField(
            Context c, int fill, int stroke, int radiusDp) {
        GradientDrawable content = new GradientDrawable();
        content.setColor(fill);
        content.setCornerRadius(dp(c, radiusDp));
        content.setStroke(dp(c, 1), stroke);
        GradientDrawable mask = new GradientDrawable();
        mask.setColor(Color.WHITE);
        mask.setCornerRadius(dp(c, radiusDp));
        return new RippleDrawable(
                ColorStateList.valueOf(0x22FFFFFF), content, mask);
    }

    /** A circular ripple — icon buttons, avatars. */
    public static RippleDrawable circleRipple(Context c, int baseColor) {
        GradientDrawable content = new GradientDrawable();
        content.setShape(GradientDrawable.OVAL);
        content.setColor(baseColor);
        GradientDrawable mask = new GradientDrawable();
        mask.setShape(GradientDrawable.OVAL);
        mask.setColor(Color.WHITE);
        return new RippleDrawable(
                ColorStateList.valueOf(0x33FFFFFF), content, mask);
    }

    /** The status-pill dot. */
    public static GradientDrawable dot(Context c, int color, int diameterPx) {
        GradientDrawable d = new GradientDrawable();
        d.setShape(GradientDrawable.OVAL);
        d.setColor(color);
        d.setSize(diameterPx, diameterPx);
        return d;
    }

    // -------------------------------------------------------------- widgets

    /**
     * An icon button: a 48dp touch target wrapping a tinted 24dp glyph,
     * optional content description. Layout params are left to the caller.
     */
    public static FrameLayout iconButton(
            final Context c, int iconRes, int tint, String description,
            final View.OnClickListener click) {
        FrameLayout button = new FrameLayout(c);
        int touch = dp(c, 48);
        button.setLayoutParams(new ViewGroup.LayoutParams(touch, touch));
        button.setBackground(circleRipple(c, Color.TRANSPARENT));
        button.setClickable(true);
        if (description != null) {
            button.setContentDescription(description);
        }
        ImageView icon = new ImageView(c);
        icon.setImageResource(iconRes);
        icon.setColorFilter(tint);
        int glyph = dp(c, 24);
        FrameLayout.LayoutParams iconLp =
                new FrameLayout.LayoutParams(glyph, glyph);
        iconLp.gravity = Gravity.CENTER;
        button.addView(icon, iconLp);
        button.setOnClickListener(click);
        return button;
    }

    /** A tinted icon view at an arbitrary size (inside a LinearLayout). */
    public static ImageView icon(Context c, int iconRes, int tint, int sizeDp) {
        ImageView icon = new ImageView(c);
        icon.setImageResource(iconRes);
        icon.setColorFilter(tint);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                dp(c, sizeDp), dp(c, sizeDp));
        icon.setLayoutParams(lp);
        return icon;
    }

    /** A styled TextView (the type scale). */
    public static TextView text(
            Context c, CharSequence value, int sizeSp, int color, boolean bold) {
        TextView text = new TextView(c);
        text.setText(value);
        text.setTextSize(TypedValue.COMPLEX_UNIT_PX, sp(c, sizeSp));
        text.setTextColor(color);
        if (bold) {
            text.setTypeface(Typeface.DEFAULT_BOLD);
        }
        return text;
    }

    /**
     * Size an existing TextView on the pinned type scale — fields and
     * buttons built by hand. The bare setTextSize(sp) would scale by the
     * device's density and outgrow the box it sits in.
     */
    public static void size(TextView text, int sizeSp) {
        text.setTextSize(TypedValue.COMPLEX_UNIT_PX, sp(text.getContext(), sizeSp));
    }

    /** One Material pill label (chips, status pills, topbar tags). */
    public static TextView pill(
            Context c, CharSequence value, int textColor, int backgroundColor) {
        TextView pill = text(c, value, 12, textColor, false);
        pill.setGravity(Gravity.CENTER_VERTICAL);
        int hPad = dp(c, 10);
        int vPad = dp(c, 4);
        pill.setPadding(hPad, vPad, hPad, vPad);
        pill.setBackground(rounded(c, backgroundColor, R_CHIP));
        return pill;
    }

    // ------------------------------------------------------ layout shorthand

    /** A LinearLayout column (optionally with a solid background). */
    public static LinearLayout column(Context c, int backgroundColor) {
        LinearLayout column = new LinearLayout(c);
        column.setOrientation(LinearLayout.VERTICAL);
        if (backgroundColor != 0) {
            column.setBackgroundColor(backgroundColor);
        }
        return column;
    }

    /** A vertically centered LinearLayout row. */
    public static LinearLayout row(Context c) {
        LinearLayout row = new LinearLayout(c);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        return row;
    }

    /** A vertically centered LinearLayout row with a solid background. */
    public static LinearLayout row(Context c, int backgroundColor) {
        LinearLayout row = row(c);
        if (backgroundColor != 0) {
            row.setBackgroundColor(backgroundColor);
        }
        return row;
    }

    /** MATCH_PARENT/WRAP_CONTENT wrappers (keep call sites short). */
    public static LinearLayout.LayoutParams linear(int width, int height) {
        return new LinearLayout.LayoutParams(width, height);
    }

    public static LinearLayout.LayoutParams margins(
            LinearLayout.LayoutParams lp, Context c,
            int left, int top, int right, int bottom) {
        lp.setMargins(dp(c, left), dp(c, top), dp(c, right), dp(c, bottom));
        return lp;
    }

    // ----------------------------------------------------------------- text

    /** Human-readable byte sizes (Settings > Resources). */
    public static String humanBytes(long bytes) {
        if (bytes < 1024) {
            return bytes + " B";
        }
        double value = bytes;
        for (String unit : new String[]{"KB", "MB", "GB"}) {
            value /= 1024.0;
            if (value < 1024.0) {
                return String.format("%.1f %s", value, unit);
            }
        }
        return String.format("%.1f TB", value / 1024.0);
    }

    /** Compact counts for Discover stats (1.2K, 3.4M...). */
    public static String formatCount(long value) {
        if (value < 1000) {
            return String.valueOf(value);
        }
        if (value < 1_000_000L) {
            return String.format("%.1fK", value / 1000.0);
        }
        return String.format("%.1fM", value / 1_000_000.0);
    }

    /**
     * optString that never hands back the literal text "null" — some
     * org.json builds produce it for JSON null values, and it leaked into
     * the UI as "Continue as null" (login) and a group heading named
     * "null" (instances). The JNI now serializes absent strings as "",
     * but the Java side keeps the guard for anything older.
     */
    public static String textOrEmpty(org.json.JSONObject object, String key,
                                     String fallback) {
        if (object == null || !object.has(key) || object.isNull(key)) {
            return fallback;
        }
        String value = object.optString(key, fallback);
        return (value == null || "null".equals(value)) ? fallback : value;
    }

    /** Relative time for instance cards + Discover ("2 d ago"). */
    public static String relativeTime(String isoTimestamp) {
        if (isoTimestamp == null || isoTimestamp.length() < 10) {
            return "";
        }
        try {
            long then = java.sql.Date.valueOf(
                    isoTimestamp.substring(0, 10)).getTime();
            long days = (System.currentTimeMillis() - then) / 86_400_000L;
            if (days <= 0) {
                return "today";
            }
            if (days == 1) {
                return "yesterday";
            }
            if (days < 30) {
                return days + " days ago";
            }
            if (days < 365) {
                return (days / 30) + " mo ago";
            }
            return (days / 365) + " y ago";
        } catch (IllegalArgumentException e) {
            return isoTimestamp.substring(0, Math.min(10, isoTimestamp.length()));
        }
    }
}
