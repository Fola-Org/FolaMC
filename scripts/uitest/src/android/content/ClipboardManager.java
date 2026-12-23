package android.content;

/** Harness shim: the clipboard accepts writes and remembers the last. */
public class ClipboardManager {

    private ClipData primary;

    public void setPrimaryClip(ClipData clip) {
        this.primary = clip;
    }

    public ClipData getPrimaryClip() {
        return primary;
    }

    public boolean hasPrimaryClip() {
        return primary != null;
    }
}
