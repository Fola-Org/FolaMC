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

    private float viewportWidth = 24f;
    private float viewportHeight = 24f;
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

    /** SVG path parser: M L H V C S Q Z (+ lowercase). */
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
        Paint paint = new Paint();
        for (Part part : parts) {
            paint.setColor(tint != 0 ? (tint | 0xFF000000) : part.color);
            canvas.drawPath(part.path, paint);
        }
        canvas.restore();
    }
}
