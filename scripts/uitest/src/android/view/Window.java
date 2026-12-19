package android.view;

import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;

/** Harness shim: the dialog window the launcher dresses. */
public class Window {

    public static final int FEATURE_NO_TITLE = 1;

    private int width = android.view.ViewGroup.LayoutParams.WRAP_CONTENT;
    private int height = android.view.ViewGroup.LayoutParams.WRAP_CONTENT;
    private float dimAmount;
    private int gravity;
    private Drawable backgroundDrawable;
    public final android.widget.FrameLayout decor =
            new android.widget.FrameLayout(null);
    public final android.view.WindowManager.LayoutParams attributes =
            new android.view.WindowManager.LayoutParams();

    public Window() {
        decor.setId(android.R.id.content);
    }

    public android.view.WindowManager.LayoutParams getAttributes() {
        return attributes;
    }

    public void setAttributes(android.view.WindowManager.LayoutParams params) {
        attributes.width = params.width;
        attributes.height = params.height;
        attributes.dimAmount = params.dimAmount;
        attributes.gravity = params.gravity;
        attributes.flags = params.flags;
    }

    public void setLayout(int width, int height) {
        this.width = width;
        this.height = height;
        attributes.width = width;
        attributes.height = height;
    }

    public int getWidth() {
        return width;
    }

    public int getHeight() {
        return height;
    }

    public void setDimAmount(float dimAmount) {
        this.dimAmount = dimAmount;
    }

    public float getDimAmount() {
        return dimAmount;
    }

    public void setGravity(int gravity) {
        this.gravity = gravity;
    }

    public int getGravity() {
        return gravity;
    }

    public void setBackgroundDrawable(Drawable drawable) {
        this.backgroundDrawable = drawable;
    }

    public Drawable getBackgroundDrawable() {
        return backgroundDrawable != null
                ? backgroundDrawable : new ColorDrawable(0);
    }

    public android.view.ViewGroup getDecorView() {
        return decor;
    }

    public View findViewById(int id) {
        return decor.findViewById(id);
    }
}
