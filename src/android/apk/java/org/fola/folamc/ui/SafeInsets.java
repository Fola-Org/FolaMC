package org.fola.folamc.ui;

import android.content.Context;
import android.os.Build;
import android.view.DisplayCutout;
import android.view.View;
import android.view.WindowInsets;

import java.util.Map;
import java.util.WeakHashMap;

/**
 * The system-bar + display-cutout insets every full-screen layer keeps
 * its chrome out of — the edge-safety kit's single source.
 *
 * <p>One listener on the activity's root ({@link #install}) stores what
 * the window reports. A layer hands its base padding to {@link #pad}
 * together with the sides that touch the glass; the view is padded at
 * once and re-padded in place whenever a later dispatch changes the
 * numbers (the first dispatch after attach, a rotation, the
 * gesture / three-button toggle) — no rebuild, no relayout of the tree
 * beyond the paddings themselves. The keyboard never counts as an inset:
 * only the system bars and the cutout do.
 *
 * <p>While the window lets the decor fit its system windows the holder
 * stores zeros, which is the honest answer (the glass is already clear).
 * The padding is what keeps the topbar off the status bar and the bottom
 * bar off the gesture bar the day the window draws edge-to-edge.
 */
public final class SafeInsets {

    /** The glass-touching sides of a padded view. */
    public static final int TOP = 1;
    public static final int BOTTOM = 1 << 1;
    public static final int LEFT = 1 << 2;
    public static final int RIGHT = 1 << 3;
    /** Both horizontal sides (a layer that spans the window's width). */
    public static final int SIDES = LEFT | RIGHT;

    public int left;
    public int top;
    public int right;
    public int bottom;

    /** The latest dispatch; a layer built between dispatches reads it. */
    private static final SafeInsets CURRENT = new SafeInsets();

    /** The registered paddings: view → {left, top, right, bottom, sides}. */
    private static final Map<View, int[]> PADDED = new WeakHashMap<View, int[]>();

    private SafeInsets() {
    }

    public static SafeInsets get() {
        return CURRENT;
    }

    /** True when nothing has been reported (or the decor already fit it). */
    public boolean isEmpty() {
        return left == 0 && top == 0 && right == 0 && bottom == 0;
    }

    /** The window width in px less the left/right insets. */
    public static int visibleWidthPx(Context c) {
        return Math.max(0, c.getResources().getDisplayMetrics().widthPixels
                - CURRENT.left - CURRENT.right);
    }

    /** The window height in px less the status-bar and navigation insets. */
    public static int visibleHeightPx(Context c) {
        return Math.max(0, c.getResources().getDisplayMetrics().heightPixels
                - CURRENT.top - CURRENT.bottom);
    }

    /**
     * Set a view's padding and add the safe insets on the sides it
     * touches the glass on. Registered, so a later insets dispatch
     * re-pads it in place.
     */
    public static void pad(View view, int leftPx, int topPx, int rightPx,
                           int bottomPx, int sides) {
        int[] base = {leftPx, topPx, rightPx, bottomPx, sides};
        PADDED.put(view, base);
        apply(view, base);
    }

    private static void apply(View view, int[] base) {
        int sides = base[4];
        view.setPadding(
                base[0] + ((sides & LEFT) != 0 ? CURRENT.left : 0),
                base[1] + ((sides & TOP) != 0 ? CURRENT.top : 0),
                base[2] + ((sides & RIGHT) != 0 ? CURRENT.right : 0),
                base[3] + ((sides & BOTTOM) != 0 ? CURRENT.bottom : 0));
    }

    /** The one listener, on the activity's root view. */
    public static void install(View root) {
        root.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
            @Override
            public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                update(v, insets);
                // Never consumed: the views behind still get the dispatch.
                return insets;
            }
        });
        // Ask for the first dispatch now (the window answers after attach).
        root.requestApplyInsets();
    }

    /** Store the system-bar + cutout insets; re-pad when they changed. */
    private static void update(View view, WindowInsets insets) {
        if (insets == null) {
            return;
        }
        int l;
        int t;
        int r;
        int b;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            // The typed insets name the bars and the cutout alone — the
            // legacy system-window insets fold the keyboard in too.
            android.graphics.Insets typed = insets.getInsets(
                    WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            l = typed.left;
            t = typed.top;
            r = typed.right;
            b = typed.bottom;
        } else {
            l = insets.getSystemWindowInsetLeft();
            t = insets.getSystemWindowInsetTop();
            r = insets.getSystemWindowInsetRight();
            b = insets.getSystemWindowInsetBottom();
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            DisplayCutout cutout = insets.getDisplayCutout();
            if (cutout != null) {
                l = Math.max(l, cutout.getSafeInsetLeft());
                t = Math.max(t, cutout.getSafeInsetTop());
                r = Math.max(r, cutout.getSafeInsetRight());
                b = Math.max(b, cutout.getSafeInsetBottom());
            }
        }
        if (l == CURRENT.left && t == CURRENT.top
                && r == CURRENT.right && b == CURRENT.bottom) {
            return;
        }
        CURRENT.left = l;
        CURRENT.top = t;
        CURRENT.right = r;
        CURRENT.bottom = b;
        for (Map.Entry<View, int[]> entry : PADDED.entrySet()) {
            apply(entry.getKey(), entry.getValue());
        }
    }
}
