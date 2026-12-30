package android.widget;

import android.content.Context;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;

/**
 * Harness shim: FrameLayout with the child-gravity subset the launcher
 * uses (CENTER, CENTER_H|CENTER_V, END|BOTTOM, ...).
 */
public class FrameLayout extends ViewGroup {

    private static final int MATCH_PARENT = ViewGroup.LayoutParams.MATCH_PARENT;
    private static final int WRAP_CONTENT = ViewGroup.LayoutParams.WRAP_CONTENT;

    public static class LayoutParams extends MarginLayoutParams {
        public int gravity;

        public LayoutParams(int width, int height) {
            super(width, height);
        }

        public LayoutParams(int width, int height, int gravity) {
            super(width, height);
            this.gravity = gravity;
        }
    }

    public FrameLayout(Context context) {
        super(context);
    }


    /** Upgrades a foreign params object to this container's type. */
    static LayoutParams normalize(ViewGroup.LayoutParams raw) {
        if (raw instanceof LayoutParams) {
            return (LayoutParams) raw;
        }
        LayoutParams out = new LayoutParams(raw.width, raw.height);
        if (raw instanceof MarginLayoutParams) {
            MarginLayoutParams margins = (MarginLayoutParams) raw;
            out.leftMargin = margins.leftMargin;
            out.topMargin = margins.topMargin;
            out.rightMargin = margins.rightMargin;
            out.bottomMargin = margins.bottomMargin;
        }
        return out;
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int wMode = MeasureSpec.getMode(widthSpec);
        int wSize = MeasureSpec.getSize(widthSpec);
        int hMode = MeasureSpec.getMode(heightSpec);
        int hSize = MeasureSpec.getSize(heightSpec);
        int hpad = getHorizontalPadding();
        int vpad = getVerticalPadding();
        int innerW = Math.max(0, wSize - hpad);
        int innerH = Math.max(0, hSize - vpad);

        int maxW = 0;
        int maxH = 0;
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) {
                continue;
            }
            ViewGroup.LayoutParams raw = child.getLayoutParams();
            if (raw instanceof MarginLayoutParams) { child.setLayoutParams(raw); }
            else { child.setLayoutParams(normalize(raw)); raw = child.getLayoutParams(); }
            ViewGroup.LayoutParams lp = raw;
            int wSpec;
            int hSpec;
            if (lp.width > 0) {
                wSpec = MeasureSpec.makeMeasureSpec(lp.width, MeasureSpec.EXACTLY);
            } else if (lp.width == MATCH_PARENT) {
                wSpec = wMode == MeasureSpec.UNSPECIFIED
                        ? MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
                        : MeasureSpec.makeMeasureSpec(innerW, MeasureSpec.EXACTLY);
            } else {
                wSpec = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
            }
            if (lp.height > 0) {
                hSpec = MeasureSpec.makeMeasureSpec(lp.height, MeasureSpec.EXACTLY);
            } else if (lp.height == MATCH_PARENT) {
                hSpec = hMode == MeasureSpec.UNSPECIFIED
                        ? MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
                        : MeasureSpec.makeMeasureSpec(innerH, MeasureSpec.EXACTLY);
            } else {
                hSpec = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
            }
            child.measure(wSpec, hSpec);
            maxW = Math.max(maxW, child.getMeasuredWidth()
                    + marginHorizontal((MarginLayoutParams) lp));
            maxH = Math.max(maxH, child.getMeasuredHeight()
                    + marginVertical((MarginLayoutParams) lp));
        }

        // Android's forceUniformHeight: a MATCH_PARENT-height child of a
        // wrap-content frame re-measures against the frame's resolved
        // height (the tallest wrap child), so backdrop views fill the
        // frame instead of collapsing to zero (the login card's deco).
        if (hMode != MeasureSpec.EXACTLY) {
            int resolvedInner = Math.max(0, maxH);
            for (int i = 0; i < getChildCount(); i++) {
                View child = getChildAt(i);
                if (child.getVisibility() == GONE) {
                    continue;
                }
                ViewGroup.LayoutParams lp = child.getLayoutParams();
                if (lp.height != MATCH_PARENT) {
                    continue;
                }
                ViewGroup.LayoutParams raw = child.getLayoutParams();
                int wSpec2;
                if (lp.width > 0) {
                    wSpec2 = MeasureSpec.makeMeasureSpec(lp.width, MeasureSpec.EXACTLY);
                } else if (lp.width == MATCH_PARENT) {
                    wSpec2 = wMode == MeasureSpec.UNSPECIFIED
                            ? MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
                            : MeasureSpec.makeMeasureSpec(innerW, MeasureSpec.EXACTLY);
                } else {
                    wSpec2 = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
                }
                child.measure(wSpec2,
                        MeasureSpec.makeMeasureSpec(resolvedInner, MeasureSpec.EXACTLY));
            }
        }

        setMeasuredDimension(
                wMode == MeasureSpec.EXACTLY ? wSize : maxW + hpad,
                hMode == MeasureSpec.EXACTLY ? hSize : maxH + vpad);
    }

    private static int marginHorizontal(MarginLayoutParams lp) {
        return lp == null ? 0 : lp.leftMargin + lp.rightMargin;
    }

    private static int marginVertical(MarginLayoutParams lp) {
        return lp == null ? 0 : lp.topMargin + lp.bottomMargin;
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        int w = r - l;
        int h = b - t;
        int hpad = getHorizontalPadding();
        int vpad = getVerticalPadding();
        int innerW = Math.max(0, w - hpad);
        int innerH = Math.max(0, h - vpad);

        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) {
                continue;
            }
            LayoutParams lp = (LayoutParams) child.getLayoutParams();
            int cw = child.getMeasuredWidth();
            int ch = child.getMeasuredHeight();
            int x = hpad + lp.leftMargin;
            int y = vpad + lp.topMargin;
            int gravity = lp.gravity;
            if ((gravity & Gravity.CENTER_HORIZONTAL) != 0) {
                x = hpad + Math.max(0, (innerW - cw) / 2) + lp.leftMargin;
            } else if ((gravity & (Gravity.END | Gravity.RIGHT)) != 0) {
                x = hpad + Math.max(0, innerW - cw) - lp.rightMargin;
            }
            if ((gravity & Gravity.CENTER_VERTICAL) != 0
                    || (gravity & Gravity.CENTER) == Gravity.CENTER) {
                y = vpad + Math.max(0, (innerH - ch) / 2) + lp.topMargin - lp.bottomMargin;
            } else if ((gravity & Gravity.BOTTOM) != 0) {
                y = vpad + Math.max(0, innerH - ch) - lp.bottomMargin;
            }
            child.layout(x, y, x + cw, y + ch);
        }
    }
}
