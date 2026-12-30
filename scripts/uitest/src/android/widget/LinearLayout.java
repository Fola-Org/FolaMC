package android.widget;

import android.content.Context;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;

import java.util.ArrayList;
import java.util.List;

/**
 * Harness shim: LinearLayout with orientation, weight distribution and
 * the child/parent gravity subset the launcher uses.
 */
public class LinearLayout extends ViewGroup {

    private static final int MATCH_PARENT = ViewGroup.LayoutParams.MATCH_PARENT;
    private static final int WRAP_CONTENT = ViewGroup.LayoutParams.WRAP_CONTENT;

    public static final int HORIZONTAL = 0;
    public static final int VERTICAL = 1;

    private int orientation = VERTICAL;
    private int gravity;
    private int showDividers;

    public LinearLayout(Context context) {
        super(context);
    }

    public static class LayoutParams extends MarginLayoutParams {
        public float weight;
        public int gravity;

        public LayoutParams(int width, int height) {
            super(width, height);
        }

        public LayoutParams(int width, int height, float weight) {
            super(width, height);
            this.weight = weight;
        }

        public LayoutParams(LayoutParams source) {
            super(source.width, source.height);
            this.weight = source.weight;
            this.leftMargin = source.leftMargin;
            this.topMargin = source.topMargin;
            this.rightMargin = source.rightMargin;
            this.bottomMargin = source.bottomMargin;
            this.gravity = source.gravity;
        }
    }

    public void setOrientation(int orientation) {
        this.orientation = orientation;
    }

    public int getOrientation() {
        return orientation;
    }

    public void setGravity(int gravity) {
        this.gravity = gravity;
    }

    public int getGravity() {
        return gravity;
    }

    public void setShowDividers(int dividers) {
        this.showDividers = dividers;
    }

    public void setDividerDrawable(Object drawable) {
    }

    public void setDividerPadding(int padding) {
    }

    public static final int SHOW_DIVIDER_NONE = 0;
    public static final int SHOW_DIVIDER_BEGINNING = 1;
    public static final int SHOW_DIVIDER_MIDDLE = 2;
    public static final int SHOW_DIVIDER_END = 4;

    public ViewGroup.LayoutParams generateDefaultLayoutParams() {
        return new LayoutParams(WRAP_CONTENT, WRAP_CONTENT);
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

    // ── measure ────────────────────────────────────────────────────────

    private static class Sized {
        View child;
        int width;
        int height;
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        List<Sized> sized = new ArrayList<Sized>();
        int wMode = MeasureSpec.getMode(widthSpec);
        int wSize = MeasureSpec.getSize(widthSpec);
        int hMode = MeasureSpec.getMode(heightSpec);
        int hSize = MeasureSpec.getSize(heightSpec);
        int hpad = getHorizontalPadding();
        int vpad = getVerticalPadding();
        int innerW = Math.max(0, (wMode == MeasureSpec.UNSPECIFIED
                ? Integer.MAX_VALUE / 4 : wSize) - hpad);
        int innerH = Math.max(0, (hMode == MeasureSpec.UNSPECIFIED
                ? Integer.MAX_VALUE / 4 : hSize) - vpad);

        int fixed = 0;
        float totalWeight = 0;
        int crossMax = 0;

        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) {
                // A gone child takes no space and is never measured.
                continue;
            }
            Sized s = new Sized();
            s.child = child;
            LayoutParams lp = normalize(child.getLayoutParams());
            child.setLayoutParams(lp);
            if (orientation == VERTICAL) {
                int childWSpec = resolve(lp.width, innerW);
                if (lp.height > 0) {
                    child.measure(childWSpec,
                            MeasureSpec.makeMeasureSpec(lp.height, MeasureSpec.EXACTLY));
                } else if (lp.height == MATCH_PARENT && hMode == MeasureSpec.EXACTLY) {
                    child.measure(childWSpec, MeasureSpec.makeMeasureSpec(innerH, MeasureSpec.EXACTLY));
                } else {
                    // WRAP / unbounded parent: children size to their natural height.
                    child.measure(childWSpec, MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED));
                }
                boolean weighted = (lp.height == 0 || lp.height == MATCH_PARENT)
                        && lp.weight > 0;
                if (weighted) {
                    child.measure(childWSpec,
                            MeasureSpec.makeMeasureSpec(innerH, MeasureSpec.AT_MOST));
                    totalWeight += lp.weight;
                } else {
                    fixed += child.getMeasuredHeight()
                            + lp.topMargin + lp.bottomMargin;
                }
                crossMax = Math.max(crossMax, child.getMeasuredWidth()
                        + lp.leftMargin + lp.rightMargin);
            } else {
                int childHSpec = resolve(lp.height, innerH);
                if (lp.width > 0) {
                    child.measure(MeasureSpec.makeMeasureSpec(lp.width, MeasureSpec.EXACTLY),
                            childHSpec);
                } else if (lp.width == MATCH_PARENT && wMode == MeasureSpec.EXACTLY) {
                    child.measure(MeasureSpec.makeMeasureSpec(innerW, MeasureSpec.EXACTLY),
                            childHSpec);
                } else {
                    // WRAP / unbounded parent: children size to their natural width.
                    child.measure(MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
                            childHSpec);
                }
                boolean weighted = (lp.width == 0 || lp.width == MATCH_PARENT)
                        && lp.weight > 0;
                if (weighted) {
                    // Preliminary: Android measures weighted children against
                    // the parent's available main size, not unbounded.
                    child.measure(MeasureSpec.makeMeasureSpec(innerW, MeasureSpec.AT_MOST),
                            childHSpec);
                    totalWeight += lp.weight;
                } else {
                    fixed += child.getMeasuredWidth()
                            + lp.leftMargin + lp.rightMargin;
                }
                crossMax = Math.max(crossMax, child.getMeasuredHeight()
                        + lp.topMargin + lp.bottomMargin);
            }
            sized.add(s);
        }

        if (totalWeight > 0) {
            int main = orientation == VERTICAL ? innerH : innerW;
            int remaining = Math.max(0, main - fixed);
            for (Sized s : sized) {
                LayoutParams lp = (LayoutParams) s.child.getLayoutParams();
                float weight = orientation == VERTICAL
                        ? ((lp.height == 0 || lp.height == MATCH_PARENT) && lp.weight > 0
                                ? lp.weight : 0)
                        : ((lp.width == 0 || lp.width == MATCH_PARENT) && lp.weight > 0
                                ? lp.weight : 0);
                if (weight > 0) {
                    int share = Math.round(remaining * weight / totalWeight);
                    if (orientation == VERTICAL) {
                        s.child.measure(
                                resolve(lp.width, innerW),
                                MeasureSpec.makeMeasureSpec(share, MeasureSpec.EXACTLY));
                    } else {
                        s.child.measure(
                                MeasureSpec.makeMeasureSpec(share, MeasureSpec.EXACTLY),
                                resolve(lp.height, innerH));
                    }
                }
            }
            // A weighted child can GROW at its final width (a wrapped text
            // re-flowing to another line) — the cross extent must follow
            // the re-measured sizes, or the container clips its own row.
            crossMax = 0;
            for (Sized s : sized) {
                LayoutParams lp = (LayoutParams) s.child.getLayoutParams();
                crossMax = Math.max(crossMax, orientation == VERTICAL
                        ? s.child.getMeasuredWidth() + lp.leftMargin + lp.rightMargin
                        : s.child.getMeasuredHeight() + lp.topMargin + lp.bottomMargin);
            }
        }

        int mainSize;
        if (orientation == VERTICAL) {
            for (Sized s : sized) {
                s.width = s.child.getMeasuredWidth()
                        + ((LayoutParams) s.child.getLayoutParams()).leftMargin
                        + ((LayoutParams) s.child.getLayoutParams()).rightMargin;
                s.height = s.child.getMeasuredHeight()
                        + ((LayoutParams) s.child.getLayoutParams()).topMargin
                        + ((LayoutParams) s.child.getLayoutParams()).bottomMargin;
            }
            mainSize = fixed;
        } else {
            mainSize = fixed;
            for (Sized s : sized) {
                s.width = s.child.getMeasuredWidth()
                        + ((LayoutParams) s.child.getLayoutParams()).leftMargin
                        + ((LayoutParams) s.child.getLayoutParams()).rightMargin;
                s.height = s.child.getMeasuredHeight()
                        + ((LayoutParams) s.child.getLayoutParams()).topMargin
                        + ((LayoutParams) s.child.getLayoutParams()).bottomMargin;
            }
        }

        int measuredW;
        int measuredH;
        if (orientation == VERTICAL) {
            measuredW = wMode == MeasureSpec.EXACTLY ? wSize : crossMax + hpad;
            measuredH = hMode == MeasureSpec.EXACTLY ? hSize : mainSize + vpad;
            if (hMode == MeasureSpec.AT_MOST) {
                measuredH = Math.min(measuredH, Math.max(0, hSize));
            }
        } else {
            measuredW = wMode == MeasureSpec.EXACTLY ? wSize : mainSize + hpad;
            measuredH = hMode == MeasureSpec.EXACTLY ? hSize : crossMax + vpad;
            if (wMode == MeasureSpec.AT_MOST) {
                measuredW = Math.min(measuredW, Math.max(0, wSize));
            }
        }
        setMeasuredDimension(measuredW, measuredH);
    }

    /** The children's total extent on the main axis (margins included). */
    private int mainExtent(boolean vertical) {
        int total = 0;
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) {
                continue;
            }
            LayoutParams lp = normalize(child.getLayoutParams());
            total += vertical
                    ? child.getMeasuredHeight() + lp.topMargin + lp.bottomMargin
                    : child.getMeasuredWidth() + lp.leftMargin + lp.rightMargin;
        }
        return total;
    }

    private static int resolve(int dimen, int available) {
        if (dimen > 0) {
            return MeasureSpec.makeMeasureSpec(dimen, MeasureSpec.EXACTLY);
        }
        if (dimen == MATCH_PARENT) {
            return MeasureSpec.makeMeasureSpec(available, MeasureSpec.EXACTLY);
        }
        return MeasureSpec.makeMeasureSpec(available, MeasureSpec.AT_MOST);
    }

    // ── layout ─────────────────────────────────────────────────────────

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        int w = r - l;
        int h = b - t;
        int hpad = getHorizontalPadding();
        int vpad = getVerticalPadding();
        int innerW = Math.max(0, w - hpad);
        int innerH = Math.max(0, h - vpad);

        // Android centers the whole child GROUP on the main axis when the
        // container's own gravity says so (the declarative screens' centered
        // columns): the flow cursor starts at the leftover space's middle.
        int cursor = orientation == VERTICAL ? getPaddingTop() : getPaddingLeft();
        if ((gravity & Gravity.CENTER_VERTICAL) != 0 && orientation == VERTICAL) {
            cursor += Math.max(0, (innerH - mainExtent(true)) / 2);
        } else if ((gravity & Gravity.CENTER_HORIZONTAL) != 0 && orientation == HORIZONTAL) {
            cursor += Math.max(0, (innerW - mainExtent(false)) / 2);
        }
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) {
                continue;
            }
            LayoutParams lp = normalize(child.getLayoutParams());
            child.setLayoutParams(lp);
            int cw = child.getMeasuredWidth();
            int ch = child.getMeasuredHeight();
            if (orientation == VERTICAL) {
                int x;
                int childGravity = lp.gravity != 0 ? lp.gravity : gravity;
                if ((childGravity & Gravity.CENTER_HORIZONTAL) != 0) {
                    x = getPaddingLeft()
                            + Math.max(0, (innerW - cw) / 2) + lp.leftMargin;
                } else if ((childGravity & (Gravity.END | Gravity.RIGHT)) != 0) {
                    x = getPaddingLeft() + Math.max(0, innerW - cw) - lp.rightMargin;
                } else {
                    x = getPaddingLeft() + lp.leftMargin;
                }
                // The child's own topMargin is the space ABOVE it (real
                // Android pushes the child itself down) — not the next
                // child's position, which is what the old order did.
                cursor += lp.topMargin;
                child.layout(x, cursor, x + cw, cursor + ch);
                cursor += ch + lp.bottomMargin;
            } else {
                int y;
                int childGravity = lp.gravity != 0 ? lp.gravity : gravity;
                if ((childGravity & Gravity.CENTER_VERTICAL) != 0
                        || (childGravity & Gravity.CENTER) == Gravity.CENTER) {
                    y = getPaddingTop() + Math.max(0, (innerH - ch) / 2) + lp.topMargin;
                } else if ((childGravity & Gravity.BOTTOM) != 0) {
                    y = getPaddingTop() + Math.max(0, innerH - ch) - lp.bottomMargin;
                } else {
                    y = getPaddingTop() + lp.topMargin;
                }
                // The child's own leftMargin is the space BEFORE it (real
                // Android pushes the child itself right).
                cursor += lp.leftMargin;
                child.layout(cursor, y, cursor + cw, y + ch);
                cursor += cw + lp.rightMargin;
            }
        }
    }
}
