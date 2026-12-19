package android.widget;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.view.View;
import android.view.View;
import android.view.ViewGroup;

/**
 * Harness shim: ListView that lays out adapter rows top-down at draw
 * time (scroll offset 0, clip at the view bounds).
 */
public class ListView extends ViewGroup {

    private ListAdapter adapter;
    private Object divider;
    private int dividerHeight;

    public ListView(Context context) {
        super(context);
    }

    public void setAdapter(ListAdapter adapter) {
        this.adapter = adapter;
    }

    public ListAdapter getAdapter() {
        return adapter;
    }

    public void setDivider(Object divider) {
        this.divider = divider;
    }

    public void setDividerHeight(int height) {
        this.dividerHeight = height;
    }

    public void setOnItemClickListener(AdapterView.OnItemClickListener listener) {
    }

    public void smoothScrollToPosition(int position) {
    }

    public void setSelection(int position) {
    }

    public ViewGroup.LayoutParams generateDefaultLayoutParams() {
        return new AbsListView.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT);
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int w = resolveDefault(widthSpec, minWidth);
        int h = resolveDefault(heightSpec, minHeight);
        setMeasuredDimension(w, h);
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        removeAllViews();
        if (adapter == null) {
            return;
        }
        int innerW = Math.max(0, getWidth() - getHorizontalPadding());
        int cursor = getPaddingTop();
        int limit = getPaddingTop() + getHeight();
        for (int i = 0; i < adapter.getCount() && cursor < limit; i++) {
            View row = adapter.getView(i, null, this);
            if (row == null) {
                continue;
            }
            addView(row, new AbsListView.LayoutParams(
                    innerW > 0 ? innerW : ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT));
            row.measure(
                    ViewGroup.getChildMeasureSpec(
                            MeasureSpec.makeMeasureSpec(innerW, MeasureSpec.EXACTLY), 0,
                            row.getLayoutParams().width),
                    ViewGroup.getChildMeasureSpec(
                            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED), 0,
                            row.getLayoutParams().height));
            row.layout(getPaddingLeft(), cursor,
                    getPaddingLeft() + row.getMeasuredWidth(),
                    cursor + row.getMeasuredHeight());
            cursor += row.getMeasuredHeight() + dividerHeight;
        }
    }

    @Override
    protected void dispatchDraw(Canvas canvas) {
        super.dispatchDraw(canvas);
    }
}
