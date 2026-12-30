package android.content.res;

/** Harness shim: the size buckets DeviceProfile reads. */
public class Configuration {
    public int smallestScreenWidthDp;
    public int screenWidthDp;
    public int screenHeightDp;
    public int orientation;
    /** The user's font scale (1 = default), as Ui.sp reads it. */
    public float fontScale = 1f;
}
