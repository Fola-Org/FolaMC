package android.widget;

import android.content.Context;
import android.view.View;
import android.text.Editable;

/** Harness shim: single-line field with an Editable-backed buffer. */
public class EditText extends TextView {

    private final Editable.Impl buffer = new Editable.Impl();
    private CharSequence hint;

    public EditText(Context context) {
        super(context);
    }

    @Override
    public void setText(CharSequence value) {
        super.setText(value);
        buffer.clear();
        buffer.append(value);
    }

    public Editable getText() {
        return buffer;
    }

    public void setHint(CharSequence hint) {
        super.setHint(hint);
        this.hint = hint;
    }

    public void setInputType(int type) {
    }

    public void addTextChangedListener(android.text.TextWatcher watcher) {
        if (watcher != null) {
            watcher.afterTextChanged(buffer);
        }
    }
}
