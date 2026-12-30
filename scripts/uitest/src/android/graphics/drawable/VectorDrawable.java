package android.graphics.drawable;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;

import java.util.ArrayList;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Harness shim: a minimal vector-renderable drawable parsed from the
 * res/drawable/*.xml material icons (viewport, fillColor, pathData).
 */
public class VectorDrawable extends Drawable {

    private static final Pattern VECTOR =
            Pattern.compile("<vector[^>]*viewportWidth=\"([\\d.]+)\"[^>]*viewportHeight=\"([\\d.]+)\"");
    private static final Pattern SIZE = Pattern.compile(
            "<vector[^>]*android:width=\"(\\d+)dp\"[^>]*android:height=\"(\\d+)dp\"");
    private static final Pattern PATH = Pattern.compile(
            "<path[^>]*android:fillColor=\"([^\"]*)\"[^>]*android:pathData=\"([^\"]*)\"");
    private static final Pattern GROUP_TRANSLATE_Y = Pattern.compile(
            "<group[^>]*android:translateY=\"([-\\d.]+)\"");

    private float viewportWidth = 24f;
    private float viewportHeight = 24f;
    private float groupTranslateY = 0f;
    private int intrinsicWidth = 48;
    private int intrinsicHeight = 48;
    private final List<Part> parts = new ArrayList<Part>();
    private int tint = 0;

    private static final class Part {
        final int color;
        final Path path;

        Part(int color, Path path) {
            this.color = color;
            this.path = path;
        }
    }

    public static VectorDrawable parse(String xml) {
        VectorDrawable drawable = new VectorDrawable();
        Matcher vector = VECTOR.matcher(xml);
        if (vector.find()) {
            drawable.viewportWidth = Float.parseFloat(vector.group(1));
            drawable.viewportHeight = Float.parseFloat(vector.group(2));
        }
        Matcher size = SIZE.matcher(xml);
        if (size.find()) {
            drawable.intrinsicWidth = Integer.parseInt(size.group(1));
            drawable.intrinsicHeight = Integer.parseInt(size.group(2));
        }
        // Material-Symbols icons carry "0 -960 960 960" glyph coordinates
        // re-homed through a <group android:translateY="960"> — the real
        // VectorDrawable applies the group transform to every child path.
        Matcher groupY = GROUP_TRANSLATE_Y.matcher(xml);
        if (groupY.find()) {
            drawable.groupTranslateY = Float.parseFloat(groupY.group(1));
        }
        Matcher path = PATH.matcher(xml);
        while (path.find()) {
            int color = parseColor(path.group(1));
            Path parsed = parsePathData(path.group(2));
            drawable.parts.add(new Part(color, parsed));
        }
        return drawable;
    }

    private static int parseColor(String value) {
        if (value == null || value.isEmpty()) {
            return 0xFF000000;
        }
        if (value.startsWith("#")) {
            long parsed = Long.parseLong(value.substring(1), 16);
            return value.length() <= 7 ? (int) (0xFF000000L | parsed) : (int) parsed;
        }
        return 0xFF000000;
    }

    /** SVG path parser: M L H V C S Q A Z (+ lowercase). */
    static Path parsePathData(String data) {
        Path path = new Path();
        Matcher matcher = Pattern.compile(
                "([MLHVCSQTAZmlhvcsqtaz])([^MLHVCSQTAZmlhvcsqtaz]*)").matcher(data);
        float cx = 0;
        float cy = 0;
        float lastCx = 0;
        float lastCy = 0;
        while (matcher.find()) {
            String cmd = matcher.group(1);
            float[] args = numbers(matcher.group(2));
            int i = 0;
            switch (cmd) {
                case "M":
                case "m": {
                    boolean rel = cmd.equals("m");
                    while (i + 1 < args.length) {
                        float x = rel ? cx + args[i] : args[i];
                        float y = rel ? cy + args[i + 1] : args[i + 1];
                        path.moveTo(x, y);
                        cx = x;
                        cy = y;
                        i += 2;
                    }
                    break;
                }
                case "L":
                case "l": {
                    boolean rel = cmd.equals("l");
                    while (i + 1 < args.length) {
                        float x = rel ? cx + args[i] : args[i];
                        float y = rel ? cy + args[i + 1] : args[i + 1];
                        path.lineTo(x, y);
                        cx = x;
                        cy = y;
                        i += 2;
                    }
                    break;
                }
                case "H":
                case "h": {
                    boolean rel = cmd.equals("h");
                    while (i < args.length) {
                        cx = rel ? cx + args[i] : args[i];
                        path.lineTo(cx, cy);
                        i += 1;
                    }
                    break;
                }
                case "V":
                case "v": {
                    boolean rel = cmd.equals("v");
                    while (i < args.length) {
                        cy = rel ? cy + args[i] : args[i];
                        path.lineTo(cx, cy);
                        i += 1;
                    }
                    break;
                }
                case "C":
                case "c": {
                    boolean rel = cmd.equals("c");
                    while (i + 5 < args.length) {
                        float x1 = rel ? cx + args[i] : args[i];
                        float y1 = rel ? cy + args[i + 1] : args[i + 1];
                        float x2 = rel ? cx + args[i + 2] : args[i + 2];
                        float y2 = rel ? cy + args[i + 3] : args[i + 3];
                        float x = rel ? cx + args[i + 4] : args[i + 4];
                        float y = rel ? cy + args[i + 5] : args[i + 5];
                        curveTo(path, cx, cy, x1, y1, x2, y2, x, y);
                        lastCx = x2;
                        lastCy = y2;
                        cx = x;
                        cy = y;
                        i += 6;
                    }
                    break;
                }
                case "S":
                case "s": {
                    boolean rel = cmd.equals("s");
                    while (i + 3 < args.length) {
                        float x2 = rel ? cx + args[i] : args[i];
                        float y2 = rel ? cy + args[i + 1] : args[i + 1];
                        float x = rel ? cx + args[i + 2] : args[i + 2];
                        float y = rel ? cy + args[i + 3] : args[i + 3];
                        float x1 = 2 * cx - lastCx;
                        float y1 = 2 * cy - lastCy;
                        curveTo(path, cx, cy, x1, y1, x2, y2, x, y);
                        lastCx = x2;
                        lastCy = y2;
                        cx = x;
                        cy = y;
                        i += 4;
                    }
                    break;
                }
                case "Q":
                case "q": {
                    boolean rel = cmd.equals("q");
                    while (i + 3 < args.length) {
                        float x1 = rel ? cx + args[i] : args[i];
                        float y1 = rel ? cy + args[i + 1] : args[i + 1];
                        float x = rel ? cx + args[i + 2] : args[i + 2];
                        float y = rel ? cy + args[i + 3] : args[i + 3];
                        path.quadTo(x1, y1, x, y);
                        cx = x;
                        cy = y;
                        i += 4;
                    }
                    break;
                }
                case "A":
                case "a": {
                    boolean rel = cmd.equals("a");
                    while (i + 6 < args.length) {
                        float rx = args[i];
                        float ry = args[i + 1];
                        float rot = (float) Math.toRadians(args[i + 2]);
                        boolean largeArc = args[i + 3] != 0;
                        boolean sweep = args[i + 4] != 0;
                        float x = rel ? cx + args[i + 5] : args[i + 5];
                        float y = rel ? cy + args[i + 6] : args[i + 6];
                        arcTo(path, cx, cy, rx, ry, rot, largeArc, sweep, x, y);
                        // an arc is not a C/S command, so a following S/s
                        // reflects off the current point (the SVG spec)
                        lastCx = x;
                        lastCy = y;
                        cx = x;
                        cy = y;
                        i += 7;
                    }
                    break;
                }
                case "Z":
                case "z":
                    path.close();
                    break;
                default:
                    break;
            }
        }
        return path;
    }

    /** SVG arc (endpoint form) → cubic Bézier segments: the spec
     * appendix F.6 centre-form conversion, split into ≤ 90° pieces, each
     * approximated with the 4/3·tan(δ/4) control-point offsets. */
    private static void arcTo(Path path, float x1, float y1, float rx, float ry,
                              float phi, boolean largeArc, boolean sweep,
                              float x2, float y2) {
        if (rx == 0f || ry == 0f || (x1 == x2 && y1 == y2)) {
            path.lineTo(x2, y2);
            return;
        }
        double cosPhi = Math.cos(phi);
        double sinPhi = Math.sin(phi);
        double hx = (x1 - x2) / 2.0;
        double hy = (y1 - y2) / 2.0;
        double x1p = cosPhi * hx + sinPhi * hy;
        double y1p = -sinPhi * hx + cosPhi * hy;
        double rx2 = rx * (double) rx;
        double ry2 = ry * (double) ry;
        double lambda = x1p * x1p / rx2 + y1p * y1p / ry2;
        if (lambda > 1) {
            double s = Math.sqrt(lambda);
            rx = (float) (rx * s);
            ry = (float) (ry * s);
            rx2 = rx * (double) rx;
            ry2 = ry * (double) ry;
        }
        double sign = (largeArc != sweep) ? 1.0 : -1.0;
        double num = rx2 * ry2 - rx2 * y1p * y1p - ry2 * x1p * x1p;
        double den = rx2 * y1p * y1p + ry2 * x1p * x1p;
        double co = sign * Math.sqrt(Math.max(0, num / Math.max(den, Double.MIN_NORMAL)));
        double cxp = co * rx * y1p / ry;
        double cyp = -co * ry * x1p / rx;
        double ccx = cosPhi * cxp - sinPhi * cyp + (x1 + x2) / 2.0;
        double ccy = sinPhi * cxp + cosPhi * cyp + (y1 + y2) / 2.0;

        double theta = angleOf(1, 0, (x1p - cxp) / rx, (y1p - cyp) / ry);
        double delta = angleOf((x1p - cxp) / rx, (y1p - cyp) / ry,
                (-x1p - cxp) / rx, (-y1p - cyp) / ry);
        if (!sweep && delta > 0) {
            delta -= 2 * Math.PI;
        } else if (sweep && delta < 0) {
            delta += 2 * Math.PI;
        }
        int segments = (int) Math.ceil(Math.abs(delta) / (Math.PI / 2));
        double step = delta / segments;
        double k = 4.0 / 3.0 * Math.tan(step / 4.0);
        double px = x1;
        double py = y1;
        double t = theta;
        for (int seg = 0; seg < segments; seg++) {
            double t2 = t + step;
            double p2 = Math.cos(phi) * rx * Math.cos(t2)
                    - Math.sin(phi) * ry * Math.sin(t2) + ccx;
            double q2 = Math.sin(phi) * rx * Math.cos(t2)
                    + Math.cos(phi) * ry * Math.sin(t2) + ccy;
            double dpx = -Math.cos(phi) * rx * Math.sin(t) - Math.sin(phi) * ry * Math.cos(t);
            double dpy = -Math.sin(phi) * rx * Math.sin(t) + Math.cos(phi) * ry * Math.cos(t);
            double dqx = -Math.cos(phi) * rx * Math.sin(t2) - Math.sin(phi) * ry * Math.cos(t2);
            double dqy = -Math.sin(phi) * rx * Math.sin(t2) + Math.cos(phi) * ry * Math.cos(t2);
            path.cubicTo(
                    (float) (px + k * dpx), (float) (py + k * dpy),
                    (float) (p2 - k * dqx), (float) (q2 - k * dqy),
                    (float) p2, (float) q2);
            px = p2;
            py = q2;
            t = t2;
        }
    }

    /** The signed angle from vector u to v (the SVG F.6.5/F.6.6 form). */
    private static double angleOf(double ux, double uy, double vx, double vy) {
        double dot = ux * vx + uy * vy;
        double len = Math.sqrt(ux * ux + uy * uy) * Math.sqrt(vx * vx + vy * vy);
        double a = Math.acos(Math.max(-1.0, Math.min(1.0, dot / Math.max(len, Double.MIN_NORMAL))));
        if (ux * vy - uy * vx < 0) {
            a = -a;
        }
        return a;
    }

    private static void curveTo(Path path, float cx, float cy,
                                float x1, float y1, float x2, float y2, float x, float y) {
        path.cubicTo(x1, y1, x2, y2, x, y);
    }

    private static final Pattern NUMBER =
            Pattern.compile("[-+]?(?:\\d+\\.?\\d*|\\.\\d+)(?:[eE][-+]?\\d+)?");

    private static float[] numbers(String raw) {
        Matcher matcher = NUMBER.matcher(raw);
        List<Float> out = new ArrayList<Float>();
        while (matcher.find()) {
            out.add(Float.parseFloat(matcher.group()));
        }
        float[] args = new float[out.size()];
        for (int i = 0; i < args.length; i++) {
            args[i] = out.get(i);
        }
        return args;
    }

    public void setTintFromFilter(int color) {
        this.tint = color;
    }

    /** Scale the dp intrinsics by the display density (Resources call). */
    public void scaleIntrinsics(float density) {
        intrinsicWidth = Math.round(intrinsicWidth * density);
        intrinsicHeight = Math.round(intrinsicHeight * density);
    }

    @Override
    public int getIntrinsicWidth() {
        return intrinsicWidth;
    }

    @Override
    public int getIntrinsicHeight() {
        return intrinsicHeight;
    }

    @Override
    public void draw(Canvas canvas) {
        android.graphics.Rect b = getBounds();
        if (b.width() <= 0 || b.height() <= 0) {
            return;
        }
        float scale = Math.min(b.width() / viewportWidth, b.height() / viewportHeight);
        canvas.save();
        canvas.translate(b.left + (b.width() - viewportWidth * scale) / 2f,
                b.top + (b.height() - viewportHeight * scale) / 2f);
        canvas.scale(scale, scale);
        if (groupTranslateY != 0f) {
            canvas.translate(0f, groupTranslateY);
        }
        Paint paint = new Paint();
        for (Part part : parts) {
            paint.setColor(tint != 0 ? (tint | 0xFF000000) : part.color);
            canvas.drawPath(part.path, paint);
        }
        canvas.restore();
    }
}
