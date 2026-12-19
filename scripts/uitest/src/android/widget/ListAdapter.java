package android.widget;

import android.view.View;
import android.view.ViewGroup;

/** Harness shim. */
public interface ListAdapter {
    int getCount();

    Object getItem(int position);

    long getItemId(int position);

    View getView(int position, View convertView, ViewGroup parent);
}
