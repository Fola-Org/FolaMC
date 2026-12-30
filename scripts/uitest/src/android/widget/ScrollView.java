package android.widget;

import android.content.Context;
import android.view.View;
import android.view.ViewGroup;

/** Harness shim: vertical scroll container (renders at scroll 0) with
 *  Android's measure rule — the child lays out unbounded and the view
 *  wraps to it (capped by the spec), so a card inside a dialog is as
 *  tall as its content, never as tall as the window. */
public class ScrollView extends FrameLayout {

    private static final int MATCH_PARENT = ViewGroup.LayoutParams.MATCH_PARENT;

    private boolean fillViewport;

    public ScrollView(Context context) {
        super(context);
    }

    public void setFillViewport(boolean fill) {
        this.fillViewport = fill;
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

        int childW = 0;
        int childH = 0;
        if (getChildCount() > 0) {
            View child = getChildAt(0);
            LayoutParams lp = normalize(child.getLayoutParams());
            child.setLayoutParams(lp);
            int wSpec = lp.width == MATCH_PARENT
                    ? wMode == MeasureSpec.UNSPECIFIED
                            ? MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
                            : MeasureSpec.makeMeasureSpec(innerW, MeasureSpec.EXACTLY)
                    : lp.width > 0
                            ? MeasureSpec.makeMeasureSpec(lp.width, MeasureSpec.EXACTLY)
                            : MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
            // The child never sees the viewport's height: it lays out to
            // its content and the view scrolls it.
            child.measure(wSpec, MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED));
            childW = child.getMeasuredWidth();
            childH = child.getMeasuredHeight();
            if (fillViewport && hMode != MeasureSpec.UNSPECIFIED && childH < innerH) {
                child.measure(wSpec, MeasureSpec.makeMeasureSpec(innerH, MeasureSpec.EXACTLY));
                childW = child.getMeasuredWidth();
                childH = child.getMeasuredHeight();
            }
        }

        int width = wMode == MeasureSpec.EXACTLY
                ? wSize : Math.min(wMode == MeasureSpec.AT_MOST ? innerW : Integer.MAX_VALUE,
                        lpWidth(childW) + hpad);
        int height = childH + vpad;
        if (hMode == MeasureSpec.EXACTLY) {
            height = hSize;
        } else if (hMode == MeasureSpec.AT_MOST) {
            height = Math.min(height, hSize);
        }
        setMeasuredDimension(width, height);
    }

    private int lpWidth(int childW) {
        if (getChildCount() == 0) {
            return 0;
        }
        LayoutParams lp = normalize(getChildAt(0).getLayoutParams());
        return childW + lp.leftMargin + lp.rightMargin;
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) {
                continue;
            }
            LayoutParams lp = normalize(child.getLayoutParams());
            child.layout(getPaddingLeft() + lp.leftMargin, getPaddingTop() + lp.topMargin,
                    getPaddingLeft() + lp.leftMargin + child.getMeasuredWidth(),
                    getPaddingTop() + lp.topMargin + child.getMeasuredHeight());
        }
    }
}
