package android.widget;

import android.content.Context;
import android.view.View;
import android.view.ViewGroup;

/** Harness shim. */
public abstract class AdapterView<T> extends ViewGroup {

    public interface OnItemClickListener {
        void onItemClick(AdapterView<?> parent, View view, int position, long id);
    }

    public AdapterView(android.content.Context context) {
        super(context);
    }
}
