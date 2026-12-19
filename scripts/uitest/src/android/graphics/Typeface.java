package android.graphics;

/** Harness shim: typefaces mapped to the AWT default families. */
public final class Typeface {

    public static final int BOLD = 1;

    public static final Typeface DEFAULT = new Typeface("SansSerif", false);
    public static final Typeface DEFAULT_BOLD = new Typeface("SansSerif", true);
    public static final Typeface MONOSPACE = new Typeface("Monospaced", false);

    public final String family;
    public final boolean bold;

    private Typeface(String family, boolean bold) {
        this.family = family;
        this.bold = bold;
    }
}
