package android.util;

/** Harness shim: logs to stderr. */
public final class Log {
    private Log() {
    }

    public static int e(String tag, String message) {
        System.err.println("E/" + tag + ": " + message);
        return 0;
    }

    public static int e(String tag, String message, Throwable t) {
        System.err.println("E/" + tag + ": " + message);
        if (t != null) {
            t.printStackTrace();
        }
        return 0;
    }

    public static int w(String tag, String message) {
        System.err.println("W/" + tag + ": " + message);
        return 0;
    }

    public static int i(String tag, String message) {
        System.out.println("I/" + tag + ": " + message);
        return 0;
    }
}
