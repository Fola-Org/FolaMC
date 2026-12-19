package android.text;

/** Harness shim: a mutable CharSequence. */
public interface Editable extends CharSequence {

    void append(CharSequence text);

    void clear();

    final class Impl implements Editable {

        private final StringBuilder builder = new StringBuilder();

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
            return builder.substring(start, end);
        }

        @Override
        public String toString() {
            return builder.toString();
        }

        @Override
        public void append(CharSequence text) {
            builder.append(text);
        }

        @Override
        public void clear() {
            builder.setLength(0);
        }

        public void replace(int start, int end, String text) {
            builder.replace(start, end, text);
        }
    }
}
