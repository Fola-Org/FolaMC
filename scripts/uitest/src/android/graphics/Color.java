package android.graphics;

/** Harness shim: color constants + parse. */
public final class Color {
    public static final int TRANSPARENT = 0x00000000;
    public static final int WHITE = 0xFFFFFFFF;
    public static final int BLACK = 0xFF000000;

    private Color() {
    }

    public static int parseColor(String value) {
        if (value.startsWith("#")) {
            // Android's rule: #RRGGBB is opaque, #AARRGGBB carries its
            // own alpha (the digit count EXCLUDES the '#').
            int digits = value.length() - 1;
            return (int) Long.parseLong(value.substring(1), 16)
                    | (digits <= 6 ? 0xFF000000 : 0);
        }
        return BLACK;
    }

    public static int alpha(int color) {
        return (color >>> 24) & 0xFF;
    }

    public static void colorToHSV(int color, float[] hsv) {
        float r = ((color >> 16) & 0xFF) / 255f;
        float g = ((color >> 8) & 0xFF) / 255f;
        float b = (color & 0xFF) / 255f;
        float max = Math.max(r, Math.max(g, b));
        float min = Math.min(r, Math.min(g, b));
        float delta = max - min;
        float hue;
        if (delta == 0) {
            hue = 0;
        } else if (max == r) {
            hue = 60 * (((g - b) / delta) % 6);
        } else if (max == g) {
            hue = 60 * (((b - r) / delta) + 2);
        } else {
            hue = 60 * (((r - g) / delta) + 4);
        }
        if (hue < 0) {
            hue += 360;
        }
        hsv[0] = hue;
        hsv[1] = max == 0 ? 0 : delta / max;
        hsv[2] = max;
    }

    public static int HSVToColor(float[] hsv) {
        float hue = hsv[0] % 360;
        float sat = Math.max(0, Math.min(1, hsv[1]));
        float val = Math.max(0, Math.min(1, hsv[2]));
        float c = val * sat;
        float x = c * (1 - Math.abs((hue / 60) % 2 - 1));
        float m = val - c;
        float r = 0;
        float g = 0;
        float b = 0;
        if (hue < 60) {
            r = c;
            g = x;
        } else if (hue < 120) {
            r = x;
            g = c;
        } else if (hue < 180) {
            g = c;
            b = x;
        } else if (hue < 240) {
            g = x;
            b = c;
        } else if (hue < 300) {
            r = x;
            b = c;
        } else {
            r = c;
            b = x;
        }
        int ri = Math.round((r + m) * 255);
        int gi = Math.round((g + m) * 255);
        int bi = Math.round((b + m) * 255);
        return 0xFF000000 | (ri << 16) | (gi << 8) | bi;
    }
}
