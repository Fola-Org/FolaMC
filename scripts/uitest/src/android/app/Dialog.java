package android.app;

import android.content.Context;
import android.view.View;
import android.view.Window;

/** Harness shim: dialog with the window decor the dialogs dress. */
public class Dialog {

    public void onBackPressed() {
    }

    private final Context context;
    private final Window window = new Window();
    private boolean showing;

    public Dialog(Context context) {
        this.context = context;
    }

    public Dialog(Context context, int theme) {
        this.context = context;
    }

    public Context getContext() {
        return context;
    }

    public Window getWindow() {
        return window;
    }

    public void requestWindowFeature(int feature) {
    }

    public void setContentView(View view) {
        window.decor.removeAllViews();
        window.decor.addView(view, new android.view.ViewGroup.LayoutParams(
                android.view.ViewGroup.LayoutParams.MATCH_PARENT,
                android.view.ViewGroup.LayoutParams.MATCH_PARENT));
    }

    public View findViewById(int id) {
        return window.decor.findViewById(id);
    }

    public void show() {
        this.showing = true;
    }

    public void dismiss() {
        this.showing = false;
    }

    public void cancel() {
        this.showing = false;
    }

    protected void onStop() {
    }

    public boolean isShowing() {
        return showing;
    }
}
