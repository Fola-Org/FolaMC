package android.text;

/** Harness shim. */
public final class TextUtils {

    public enum TruncateAt {
        START, MIDDLE, END
    }

    private TextUtils() {
    }

    public static boolean isEmpty(CharSequence value) {
        return value == null || value.length() == 0;
    }

    public static boolean isDigitsOnly(CharSequence value) {
        if (value == null) {
            return false;
        }
        for (int i = 0; i < value.length(); i++) {
            if (!Character.isDigit(value.charAt(i))) {
                return false;
            }
        }
        return true;
    }
}
