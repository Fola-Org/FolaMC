package android.text.style;

/** Harness shim: spans are not painted — the harness draws flat text. */
public class ForegroundColorSpan {

    private final int color;

    public ForegroundColorSpan(int color) {
        this.color = color;
    }

    public int getForegroundColor() {
        return color;
    }
}
