package android.widget;

import android.content.Context;
import android.view.View;
import android.view.ViewGroup;

/** Harness shim: vertical scroll container (renders at scroll 0). */
public class ScrollView extends FrameLayout {

    private boolean fillViewport;

    public ScrollView(Context context) {
        super(context);
    }

    public void setFillViewport(boolean fill) {
        this.fillViewport = fill;
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        super.onMeasure(widthSpec, heightSpec);
        if (getChildCount() > 0 && fillViewport
                && MeasureSpec.getMode(heightSpec) == MeasureSpec.EXACTLY) {
            View child = getChildAt(0);
            int innerH = getMeasuredHeight() - getVerticalPadding();
            int innerW = getMeasuredWidth() - getHorizontalPadding();
            if (child.getMeasuredHeight() < innerH) {
                child.measure(
                        MeasureSpec.makeMeasureSpec(innerW, MeasureSpec.EXACTLY),
                        MeasureSpec.makeMeasureSpec(innerH, MeasureSpec.EXACTLY));
            }
        }
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) {
                continue;
            }
            child.layout(getPaddingLeft(), getPaddingTop(),
                    getPaddingLeft() + child.getMeasuredWidth(),
                    getPaddingTop() + child.getMeasuredHeight());
        }
    }
}
