package android.net;

/** Harness shim. */
public class Uri {

    /** Harness shim: parse into a plain opaque Uri. */
    public static Uri parse(String s) {
        Uri uri = new Uri();
        uri.encoded = s;
        return uri;
    }
    private String encoded;

    public String toString() {
        return encoded == null ? "" : encoded;
    }

    public String getPath() {
        return null;
    }

}
