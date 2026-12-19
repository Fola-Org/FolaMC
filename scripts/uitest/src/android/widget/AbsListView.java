package android.widget;

import android.content.Context;
import android.view.ViewGroup;

/** Harness shim. */
public abstract class AbsListView extends ViewGroup {

    public static class LayoutParams extends ViewGroup.LayoutParams {

        public static final int ITEM_VIEW_TYPE_IGNORE = -1;
        public static final int ITEM_VIEW_TYPE_HEADER_OR_FOOTER = -2;

        public LayoutParams(int width, int height) {
            super(width, height);
        }
    }

    public interface OnScrollListener {
        void onScrollStateChanged(AbsListView view, int scrollState);
    }

    public AbsListView(Context context) {
        super(context);
    }

    public void setOnScrollListener(OnScrollListener listener) {
    }

    public void setVerticalScrollBarEnabled(boolean on) {
    }

    public void smoothScrollBy(int distance, int duration) {
    }
}
