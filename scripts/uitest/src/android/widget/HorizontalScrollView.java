package android.widget;

import android.content.Context;
import android.view.View;

/** Harness shim: horizontal scroll container (renders at scroll 0). */
public class HorizontalScrollView extends FrameLayout {

    public HorizontalScrollView(Context context) {
        super(context);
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
