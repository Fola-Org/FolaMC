package android.widget;

import android.content.Context;
import android.view.View;

/** Harness shim: the launcher never mounts platform buttons anymore. */
public class Button extends TextView {

    public Button(Context context) {
        super(context);
    }
}
