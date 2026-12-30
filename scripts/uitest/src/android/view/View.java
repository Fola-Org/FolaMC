package android.view;

import android.content.Context;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.os.Handler;

import java.util.HashMap;
import java.util.Map;

/**
 * Harness shim: the View base with a deterministic measure/layout/draw
 * protocol (no animation-frame pipeline; Motion.seen renders end state).
 */
public class View {

    boolean clipToOutline;
    ViewOutlineProvider outlineProvider;

    public View findViewWithTag(int tag) {
        return null;
    }

    private float rotation;

    public void setRotation(float degrees) {
        this.rotation = degrees;
    }

    public float getRotation() {
        return rotation;
    }


    public interface OnClickListener {
        void onClick(View v);
    }

    public interface OnTouchListener {
        boolean onTouch(View v, MotionEvent event);
    }

    public interface OnFocusChangeListener {
        void onFocusChange(View v, boolean hasFocus);
    }

    public interface OnLongClickListener {
        boolean onLongClick(View v);
    }

    public interface OnApplyWindowInsetsListener {
        WindowInsets onApplyWindowInsets(View v, WindowInsets insets);
    }

    public interface OnLayoutChangeListener {
        void onLayoutChange(View v, int left, int top, int right, int bottom,
                int oldLeft, int oldTop, int oldRight, int oldBottom);
    }

    public static final int VISIBLE = 0;
    public static final int INVISIBLE = 1;
    public static final int GONE = 2;
    public static final int LAYER_TYPE_NONE = 0;
    public static final int LAYER_TYPE_SOFTWARE = 1;

    // measure spec helpers (View.MeasureSpec on device)
    public static final class MeasureSpec {
        public static final int EXACTLY = 0x40000000;
        public static final int AT_MOST = 0x80000000;
        public static final int UNSPECIFIED = 0;
        public static final int MODE_MASK = 0xC0000000;

        public static int makeMeasureSpec(int size, int mode) {
            return size | mode;
        }

        public static int getSize(int spec) {
            return spec & ~MODE_MASK;
        }

        public static int getMode(int spec) {
            return spec & MODE_MASK;
        }
    }

    protected final Context context;
    ViewGroup parent;
    ViewGroup rootForFind = null;
    int id;
    final Map<Integer, Object> tags = new HashMap<Integer, Object>();
    Object tag;

    protected int visibility = VISIBLE;
    protected CharSequence contentDescription;
    Drawable background;
    int backgroundColor = -1;

    int left, top, right, bottom;
    int measuredWidth, measuredHeight;
    protected int minWidth, minHeight;

    float alpha = 1f;
    float translationX, translationY;
    float scaleX = 1f, scaleY = 1f;
    float elevation;
    int layerType = LAYER_TYPE_NONE;

    OnClickListener clickListener;
    OnTouchListener touchListener;
    OnFocusChangeListener focusChangeListener;
    OnLongClickListener longClickListener;
    OnApplyWindowInsetsListener insetsListener;
    boolean clickable;

    ViewGroup.LayoutParams layoutParams = new ViewGroup.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);

    public View(Context context) {
        this.context = context;
    }

    public Context getContext() {
        return context;
    }

    public Resources getResources() {
        return context.getResources();
    }

    // ── ids + tags ─────────────────────────────────────────────────────

    public int getId() {
        return id;
    }

    public void setId(int id) {
        this.id = id;
    }

    public void setTag(Object tag) {
        this.tag = tag;
    }

    public Object getTag() {
        return tag;
    }

    public void setTag(int key, Object value) {
        tags.put(key, value);
    }

    public Object getTag(int key) {
        return tags.get(key);
    }

    // ── appearance ─────────────────────────────────────────────────────

    public void setBackground(Drawable drawable) {
        this.background = drawable;
    }

    public void setBackgroundColor(int color) {
        this.background = null;
        this.backgroundColor = color;
    }

    public void setBackgroundResource(int res) {
        Drawable drawable = getResources().getDrawable(res);
        if (drawable != null) {
            this.background = drawable;
        }
    }

    public Drawable getBackground() {
        return background;
    }

    public void setVisibility(int visibility) {
        this.visibility = visibility;
    }

    public int getVisibility() {
        return visibility;
    }

    public void setClipToOutline(boolean clip) {
        this.clipToOutline = clip;
    }

    public void setOutlineProvider(ViewOutlineProvider provider) {
        this.outlineProvider = provider;
    }

    public void setMinimumWidth(int width) {
        this.minWidth = width;
    }

    public void setMinimumHeight(int height) {
        this.minHeight = height;
    }

    public void setAlpha(float alpha) {
        this.alpha = alpha;
    }

    public float getAlpha() {
        return alpha;
    }

    public void setTranslationX(float translationX) {
        this.translationX = translationX;
    }

    public void setTranslationY(float translationY) {
        this.translationY = translationY;
    }

    public float getTranslationX() {
        return translationX;
    }

    public float getTranslationY() {
        return translationY;
    }

    public void setScaleX(float scaleX) {
        this.scaleX = scaleX;
    }

    public void setScaleY(float scaleY) {
        this.scaleY = scaleY;
    }

    public float getScaleX() {
        return scaleX;
    }

    public float getScaleY() {
        return scaleY;
    }

    public void setElevation(float elevation) {
        this.elevation = elevation;
    }

    public void setLayerType(int type, Object paint) {
        this.layerType = type;
    }

    public void setClipToPadding(boolean clip) {
    }

    public void setClipChildren(boolean clip) {
    }

    public void setHorizontalScrollBarEnabled(boolean on) {
    }

    public void setVerticalScrollBarEnabled(boolean on) {
    }

    public void setSelected(boolean selected) {
    }

    public void setContentDescription(CharSequence description) {
        this.contentDescription = description;
    }

    public CharSequence getContentDescription() {
        return contentDescription;
    }

    public void setClickable(boolean clickable) {
        this.clickable = clickable;
    }

    public boolean isClickable() {
        return clickable;
    }

    /** Harness shim: the render tree is always attached. */
    public boolean isAttachedToWindow() {
        return true;
    }

    public void setFocusable(boolean focusable) {
    }

    public void setFocusableInTouchMode(boolean focusable) {
    }

    public void setPressed(boolean pressed) {
    }

    public boolean isSelected() {
        return false;
    }

    public boolean requestFocus() {
        return true;
    }

    public void clearFocus() {
    }

    // ── listeners ──────────────────────────────────────────────────────

    public void setOnClickListener(OnClickListener listener) {
        this.clickListener = listener;
        this.clickable = true;
    }

    public void setOnTouchListener(OnTouchListener listener) {
        this.touchListener = listener;
    }

    public void setOnFocusChangeListener(OnFocusChangeListener listener) {
        this.focusChangeListener = listener;
    }

    public void setOnLongClickListener(OnLongClickListener listener) {
        this.longClickListener = listener;
    }

    public void setOnApplyWindowInsetsListener(OnApplyWindowInsetsListener listener) {
        this.insetsListener = listener;
    }

    public void addOnLayoutChangeListener(OnLayoutChangeListener listener) {
        // (the harness layout pass does not report changes; nothing fires)
    }

    /** Harness shim: accepted for the device's draw-flag semantics; the
     *  harness always draws every view's onDraw. */
    public void setWillNotDraw(boolean willNotDraw) {
    }

    public void requestApplyInsets() {
        // The harness window has no bars: a dispatch reports zero insets.
        if (insetsListener != null) {
            insetsListener.onApplyWindowInsets(this, new WindowInsets());
        }
    }

    public boolean onTouchEvent(MotionEvent event) {
        return false;
    }

    public boolean performClick() {
        if (clickListener != null) {
            clickListener.onClick(this);
            return true;
        }
        return false;
    }

    // ── layout params + tree ───────────────────────────────────────────

    public ViewGroup.LayoutParams getLayoutParams() {
        return layoutParams;
    }

    public void setLayoutParams(ViewGroup.LayoutParams params) {
        this.layoutParams = params;
    }

    public ViewGroup getParent() {
        return parent;
    }

    public View findViewById(int id) {
        if (this.id == id) {
            return this;
        }
        if (this instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) this;
            for (int i = 0; i < group.getChildCount(); i++) {
                View found = group.getChildAt(i).findViewById(id);
                if (found != null) {
                    return found;
                }
            }
        }
        return null;
    }

    public void bringToFront() {
        if (parent != null) {
            parent.bringChildToFront(this);
        }
    }

    public void getLocationInWindow(int[] out) {
        int x = left;
        int y = top;
        View current = parent;
        while (current != null) {
            x += current.left;
            y += current.top;
            current = current.parent;
        }
        out[0] = x;
        out[1] = y;
    }

    public int getWidth() {
        return right - left;
    }

    public int getHeight() {
        return bottom - top;
    }

    public int getLeft() {
        return left;
    }

    public int getTop() {
        return top;
    }

    public int getScrollY() {
        return 0;
    }

    public int getScrollX() {
        return 0;
    }

    public void scrollTo(int x, int y) {
    }

    public int getRight() {
        return right;
    }

    public int getBottom() {
        return bottom;
    }

    public int getMeasuredWidth() {
        return measuredWidth;
    }

    public int getMeasuredHeight() {
        return measuredHeight;
    }

    public int getPaddingLeft() {
        return padding.left;
    }

    public int getPaddingTop() {
        return padding.top;
    }

    public int getPaddingRight() {
        return padding.right;
    }

    public int getPaddingBottom() {
        return padding.bottom;
    }

    protected final Rect padding = new Rect(0, 0, 0, 0);

    public void setPadding(int l, int t, int r, int b) {
        padding.set(l, t, r, b);
        onPaddingChanged();
    }

    protected void onPaddingChanged() {
    }

    protected int getHorizontalPadding() {
        return padding.left + padding.right;
    }

    protected int getVerticalPadding() {
        return padding.top + padding.bottom;
    }

    // ── scheduling ─────────────────────────────────────────────────────

    public boolean post(Runnable runnable) {
        runnable.run();
        return true;
    }

    public boolean postDelayed(Runnable runnable, long delayMs) {
        new Handler().postDelayed(runnable, delayMs);
        return true;
    }

    public boolean postOnAnimation(Runnable runnable) {
        // Harness: animation loops never run; renders snapshot state.
        return true;
    }

    public void removeCallbacks(Runnable runnable) {
        new Handler().removeCallbacks(runnable);
    }

    public void invalidate() {
    }

    public void requestLayout() {
    }

    public ViewPropertyAnimator animate() {
        return new ViewPropertyAnimator(this);
    }

    // ── measure / layout / draw ────────────────────────────────────────

    public final void measure(int widthSpec, int heightSpec) {
        onMeasure(widthSpec, heightSpec);
    }

    protected void onMeasure(int widthSpec, int heightSpec) {
        int w = resolveDefault(widthSpec, minWidth);
        int h = resolveDefault(heightSpec, minHeight);
        setMeasuredDimension(w, h);
    }

    protected final void setMeasuredDimension(int w, int h) {
        this.measuredWidth = w;
        this.measuredHeight = h;
    }

    protected static int resolveDefault(int spec, int minimum) {
        int mode = MeasureSpec.getMode(spec);
        int size = MeasureSpec.getSize(spec);
        if (mode == MeasureSpec.EXACTLY) {
            return size;
        }
        if (mode == MeasureSpec.AT_MOST) {
            return Math.min(size, Math.max(minimum, size == 0 ? minimum : minimum));
        }
        return Math.max(minimum, size);
    }

    public final void layout(int l, int t, int r, int b) {
        this.left = l;
        this.top = t;
        this.right = r;
        this.bottom = b;
        if (this instanceof ViewGroup) {
            ((ViewGroup) this).onLayout(false, l, t, r, b);
        }
    }

    protected void dispatchDraw(Canvas canvas) {
    }

    public final void draw(Canvas canvas) {
        if (visibility == GONE) {
            return;
        }
        canvas.save();
        if (visibility == INVISIBLE) {
            canvas.restore();
            return;
        }
        if (alpha < 1f) {
            canvas.awt().setComposite(java.awt.AlphaComposite.SrcOver
                    .derive(alpha));
        }
        if (background != null) {
            background.setBounds(0, 0, getWidth(), getHeight());
            background.draw(canvas);
        } else if (backgroundColor != -1) {
            Paint paint = new Paint();
            paint.setColor(backgroundColor);
            canvas.drawRect(0, 0, getWidth(), getHeight(), paint);
        }
        onDraw(canvas);
        if (this instanceof ViewGroup) {
            ((ViewGroup) this).dispatchDraw(canvas);
        }
        canvas.restore();
    }

    protected void onDraw(Canvas canvas) {
    }

    protected void onAttachedToWindow() {
    }

    protected void onDetachedFromWindow() {
    }

    void attach() {
        onAttachedToWindow();
    }

    void detach() {
        onDetachedFromWindow();
    }
}
