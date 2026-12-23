package android.content;

/** Harness shim: pickers never run in renders. */
public class ClipData {

    public CharSequence label;
    public CharSequence text;

    public static ClipData newPlainText(CharSequence label, CharSequence text) {
        ClipData data = new ClipData();
        data.label = label;
        data.text = text;
        return data;
    }

    /** Harness shim. */
    public static class Item {
        public android.net.Uri getUri() {
            return null;
        }
    }

    public int getItemCount() {
        return 0;
    }

    public Item getItemAt(int index) {
        return new Item();
    }
}
