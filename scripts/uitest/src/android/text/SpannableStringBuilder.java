package android.text;

/**
 * Harness shim: the builder flattens to its plain text — spans are
 * recorded and dropped, because the harness paints one color per view.
 * The real framework paints ForegroundColorSpan runs per line.
 */
public class SpannableStringBuilder implements CharSequence {

    public static final int SPAN_EXCLUSIVE_EXCLUSIVE = 33;

    private final StringBuilder builder = new StringBuilder();

    public SpannableStringBuilder append(CharSequence text) {
        builder.append(text);
        return this;
    }

    public SpannableStringBuilder append(String text) {
        builder.append(text);
        return this;
    }

    public SpannableStringBuilder append(char c) {
        builder.append(c);
        return this;
    }

    public void setSpan(Object what, int start, int end, int flags) {
        // not painted by the harness
    }

    @Override
    public int length() {
        return builder.length();
    }

    @Override
    public char charAt(int index) {
        return builder.charAt(index);
    }

    @Override
    public CharSequence subSequence(int start, int end) {
        return builder.subSequence(start, end);
    }

    @Override
    public String toString() {
        return builder.toString();
    }
}
