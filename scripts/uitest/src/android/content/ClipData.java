package android.content;

/** Harness shim: pickers never run in renders. */
public class ClipData {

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
