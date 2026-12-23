package android.view;

import android.content.Context;
import android.graphics.Canvas;

import java.util.ArrayList;
import java.util.List;

/**
 * Harness shim: ViewGroup with the add/remove/dispatch plumbing and the
 * shared margin params. Subclasses implement their layout algorithms.
 */
public abstract class ViewGroup extends View {

    public static class LayoutParams {
        public static final int MATCH_PARENT = -1;
        public static final int WRAP_CONTENT = -2;

        public int width;
        public int height;

        public LayoutParams(int width, int height) {
            this.width = width;
            this.height = height;
        }

        public LayoutParams(LayoutParams source) {
            this.width = source.width;
            this.height = source.height;
        }
    }

    public static class MarginLayoutParams extends LayoutParams {
        public int leftMargin;
        public int topMargin;
        public int rightMargin;
        public int bottomMargin;

        public MarginLayoutParams(int width, int height) {
            super(width, height);
        }

        public void setMargins(int left, int top, int right, int bottom) {
            this.leftMargin = left;
            this.topMargin = top;
            this.rightMargin = right;
            this.bottomMargin = bottom;
        }
    }

    public interface OnHierarchyChangeListener {
        void onChildViewAdded(View parent, View child);

        void onChildViewRemoved(View parent, View child);
    }

    protected final List<View> children = new ArrayList<View>();
    private boolean clipChildren = true;

    public ViewGroup(Context context) {
        super(context);
    }

    public void addView(View child, int index) {
        addView(child, index, child.getLayoutParams());
    }

    public void addView(View child) {
        addView(child, generateDefaultLayoutParams());
    }

    public ViewGroup.LayoutParams generateDefaultLayoutParams() {
        return new LayoutParams(
                LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
    }

    public void addView(View child, int width, int height) {
        addView(child, new LayoutParams(width, height));
    }

    public void addView(View child, LayoutParams params) {
        if (child.parent != null) {
            child.parent.removeView(child);
        }
        child.parent = this;
        child.layoutParams = params;
        children.add(child);
        child.attach();
    }

    public void addView(View child, int index, LayoutParams params) {
        if (child.parent != null) {
            child.parent.removeView(child);
        }
        child.parent = this;
        child.layoutParams = params;
        children.add(index, child);
        child.attach();
    }

    public void removeViewAt(int index) {
        if (index >= 0 && index < children.size()) {
            removeView(children.get(index));
        }
    }

    public void removeView(View child) {
        children.remove(child);
        child.parent = null;
        child.detach();
    }

    public void removeAllViews() {
        for (View child : new ArrayList<View>(children)) {
            removeView(child);
        }
    }

    public View getChildAt(int index) {
        return children.get(index);
    }

    public int getChildCount() {
        return children.size();
    }

    public int indexOfChild(View child) {
        return children.indexOf(child);
    }

    public void bringChildToFront(View child) {
        children.remove(child);
        children.add(child);
    }

    public void setDescendantFocusability(int focusability) {
    }

    public static final int FOCUS_BEFORE_DESCENDANTS = 2;
    public static final int FOCUS_AFTER_DESCENDANTS = 4;

    /** Android's child spec resolution for one dimension. */
    public static int getChildMeasureSpec(int parentSpec, int padding, int childDimension) {
        int mode = View.MeasureSpec.getMode(parentSpec);
        int size = Math.max(0, View.MeasureSpec.getSize(parentSpec) - padding);
        if (childDimension > 0) {
            return View.MeasureSpec.makeMeasureSpec(childDimension,
                    View.MeasureSpec.EXACTLY);
        }
        if (childDimension == LayoutParams.MATCH_PARENT) {
            return View.MeasureSpec.makeMeasureSpec(size,
                    mode == View.MeasureSpec.UNSPECIFIED
                            ? View.MeasureSpec.UNSPECIFIED : View.MeasureSpec.EXACTLY);
        }
        return View.MeasureSpec.makeMeasureSpec(size,
                mode == View.MeasureSpec.UNSPECIFIED
                        ? View.MeasureSpec.UNSPECIFIED : View.MeasureSpec.AT_MOST);
    }

    protected abstract void onLayout(boolean changed, int l, int t, int r, int b);

    @Override
    protected void dispatchDraw(Canvas canvas) {
        canvas.save();
        if (clipChildren) {
            canvas.clipRect(0, 0, getWidth(), getHeight());
        }
        for (View child : children) {
            if (child.visibility == GONE) {
                continue;
            }
            canvas.save();
            canvas.translate(child.left, child.top);
            child.draw(canvas);
            canvas.restore();
        }
        canvas.restore();
    }
}
