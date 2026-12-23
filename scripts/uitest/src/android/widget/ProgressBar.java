package android.widget;

import android.content.Context;
import android.content.res.ColorStateList;
import android.view.View;

/** Harness shim: the determinate progress bars (dialogs). */
public class ProgressBar extends View {

    private int max = 100;
    private int progress;
    private boolean indeterminate;
    private ColorStateList tint;

    public ProgressBar(Context context) {
        super(context);
    }

    public ProgressBar(Context context, Object attrs, int defStyleAttr) {
        super(context);
    }

    public void setMax(int max) {
        this.max = max;
    }

    public int getMax() {
        return max;
    }

    public void setProgress(int progress) {
        this.progress = progress;
    }

    public int getProgress() {
        return progress;
    }

    public void setIndeterminate(boolean indeterminate) {
        this.indeterminate = indeterminate;
    }

    public boolean isIndeterminate() {
        return indeterminate;
    }

    public void setProgressTintList(ColorStateList tint) {
        this.tint = tint;
    }
}
