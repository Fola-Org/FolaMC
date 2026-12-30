package android.widget;

import android.content.Context;
import android.graphics.drawable.Drawable;
import android.view.View;

/** Harness shim: popups are not part of static renders. */
public class PopupWindow {

    public PopupWindow(View content, int width, int height, boolean focusable) {
    }

    public void setBackgroundDrawable(Drawable drawable) {
    }

    public void setOutsideTouchable(boolean touchable) {
    }

    public void showAtLocation(View parent, int gravity, int x, int y) {
    }

    public void showAsDropDown(View anchor) {
    }

    public void showAsDropDown(View anchor, int x, int y) {
    }

    public void dismiss() {
        if (onDismissListener != null) {
            onDismissListener.onDismiss();
        }
    }

    public interface OnDismissListener {
        void onDismiss();
    }

    private OnDismissListener onDismissListener;

    public void setOnDismissListener(OnDismissListener listener) {
        this.onDismissListener = listener;
    }
}
