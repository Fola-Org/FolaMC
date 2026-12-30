package android.graphics;

import java.awt.BasicStroke;
import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.Shape;
import java.awt.geom.AffineTransform;
import java.awt.geom.Path2D;
import java.awt.geom.Rectangle2D;
import java.awt.image.BufferedImage;
import java.util.ArrayDeque;
import java.util.Deque;

/**
 * Harness shim: Canvas backed by a BufferedImage's Graphics2D. Supports
 * the save/translate/rotate/restore subset the launcher's custom views
 * draw with (HomeBackgroundView paths, SkinRenderer points).
 */
public class Canvas {

    private final Graphics2D g;
    private final BufferedImage surface;
    private final Deque<AffineTransform> stack = new ArrayDeque<AffineTransform>();
    private final Deque<Shape> clips = new ArrayDeque<Shape>();
    private final Deque<java.awt.Composite> composites = new ArrayDeque<java.awt.Composite>();

    public Canvas(BufferedImage surface) {
        this.surface = surface;
        this.g = surface.createGraphics();
        // A defined initial clip keeps save/restore symmetry (getClip never null).
        this.g.setClip(new java.awt.geom.Rectangle2D.Float(
                0, 0, surface.getWidth(), surface.getHeight()));
        this.g.setRenderingHint(RenderingHints.KEY_ANTIALIASING,
                RenderingHints.VALUE_ANTIALIAS_ON);
        this.g.setRenderingHint(RenderingHints.KEY_STROKE_CONTROL,
                RenderingHints.VALUE_STROKE_PURE);
    }

    /** Harness shim: a canvas that draws INTO a Bitmap (ShapeDeco's
     *  opaque stamp pass). The bitmap caches its backing image, so the
     *  edits land in the same image later draws read. */
    public Canvas(Bitmap bitmap) {
        this(bitmap.toImage());
    }

    public int getWidth() {
        return surface.getWidth();
    }

    public int getHeight() {
        return surface.getHeight();
    }

    public Graphics2D awt() {
        return g;
    }

    public int save() {
        stack.push(g.getTransform());
        clips.push(g.getClip());
        composites.push(g.getComposite());
        return stack.size();
    }

    public void restore() {
        AffineTransform previous = stack.poll();
        Shape clip = clips.poll();
        java.awt.Composite composite = composites.poll();
        if (previous != null) {
            g.setTransform(previous);
        }
        if (clip != null) {
            g.setClip(clip);
        }
        if (composite != null) {
            g.setComposite(composite);
        }
    }

    public void restoreToCount(int count) {
        while (stack.size() >= count && !stack.isEmpty()) {
            restore();
        }
    }

    public void translate(float dx, float dy) {
        g.translate(dx, dy);
    }

    public void rotate(float degrees, float px, float py) {
        g.rotate(Math.toRadians(degrees), px, py);
    }

    public void rotate(float degrees) {
        g.rotate(Math.toRadians(degrees));
    }

    public void scale(float sx, float sy) {
        g.scale(sx, sy);
    }

    public void drawColor(int color) {
        g.setColor(new java.awt.Color(color, true));
        g.fill(new Rectangle2D.Float(0, 0, surface.getWidth(), surface.getHeight()));
    }

    public void drawRect(float l, float t, float r, float b, Paint paint) {
        apply(paint);
        Shape shape = new Rectangle2D.Float(l, t, r - l, b - t);
        fillOrDraw(shape, paint);
    }

    public void drawRoundRect(float l, float t, float r, float b,
                              float rx, float ry, Paint paint) {
        apply(paint);
        fillOrDraw(new java.awt.geom.RoundRectangle2D.Float(
                l, t, r - l, b - t, rx * 2, ry * 2), paint);
    }

    public void drawCircle(float cx, float cy, float radius, Paint paint) {
        apply(paint);
        fillOrDraw(new java.awt.geom.Ellipse2D.Float(
                cx - radius, cy - radius, radius * 2, radius * 2), paint);
    }

    public void drawPath(Path path, Paint paint) {
        apply(paint);
        fillOrDraw(path.path2d, paint);
    }

    public void drawPoint(float x, float y, Paint paint) {
        apply(paint);
        g.fill(new Rectangle2D.Float(x, y, 1f, 1f));
    }

    public void drawBitmap(Bitmap bitmap, float l, float t, Paint paint) {
        drawBitmap(bitmap, null,
                new RectF(l, t, l + bitmap.getWidth(), t + bitmap.getHeight()), paint);
    }

    /** The scaled draw: src rect (null = whole bitmap) into dst, with the
     *  paint's alpha as one flat pass over the whole image. */
    public void drawBitmap(Bitmap bitmap, Rect src, RectF dst, Paint paint) {
        int alpha = paint == null ? 255 : (paint.getColor() >>> 24);
        java.awt.Composite old = g.getComposite();
        if (alpha < 255) {
            g.setComposite(java.awt.AlphaComposite.getInstance(
                    java.awt.AlphaComposite.SRC_OVER, alpha / 255f));
        }
        java.awt.image.BufferedImage image = bitmap.toImage();
        if (src != null) {
            image = image.getSubimage(src.left, src.top,
                    src.right - src.left, src.bottom - src.top);
        }
        g.drawImage(image, Math.round(dst.left), Math.round(dst.top),
                Math.round(dst.right) - Math.round(dst.left),
                Math.round(dst.bottom) - Math.round(dst.top), null);
        g.setComposite(old);
    }

    public boolean clipRect(float l, float t, float r, float b) {
        g.clip(new Rectangle2D.Float(l, t, r - l, b - t));
        return true;
    }

    private void apply(Paint paint) {
        g.setColor(new java.awt.Color(paint.getColor(), true));
        if (paint.getStyle() == Paint.Style.STROKE) {
            g.setStroke(paint.awtStroke());
        }
    }

    private void fillOrDraw(Shape shape, Paint paint) {
        if (paint.getStyle() == Paint.Style.STROKE) {
            g.draw(shape);
        } else {
            g.fill(shape);
        }
    }
}
