package android.graphics;

/** Harness shim: Path backed by java.awt.geom.Path2D. */
public class Path {

    public enum Direction {
        CW, CCW
    }

    public final java.awt.geom.Path2D.Float path2d =
            new java.awt.geom.Path2D.Float(java.awt.geom.Path2D.WIND_NON_ZERO);

    public Path() {
    }

    public void reset() {
        path2d.reset();
    }

    public void moveTo(float x, float y) {
        path2d.moveTo(x, y);
    }

    public void lineTo(float x, float y) {
        path2d.lineTo(x, y);
    }

    public void quadTo(float x1, float y1, float x2, float y2) {
        path2d.quadTo(x1, y1, x2, y2);
    }

    public void cubicTo(float x1, float y1, float x2, float y2, float x3, float y3) {
        path2d.curveTo(x1, y1, x2, y2, x3, y3);
    }

    public void close() {
        path2d.closePath();
    }

    public void addCircle(float cx, float cy, float radius, Direction dir) {
        path2d.append(new java.awt.geom.Ellipse2D.Float(
                cx - radius, cy - radius, radius * 2, radius * 2), false);
    }

    public void addRect(float left, float top, float right, float bottom, Direction dir) {
        path2d.append(new java.awt.geom.Rectangle2D.Float(
                left, top, right - left, bottom - top), false);
    }

    public void addOval(float left, float top, float right, float bottom, Direction dir) {
        path2d.append(new java.awt.geom.Ellipse2D.Float(
                left, top, right - left, bottom - top), false);
    }

    public boolean isEmpty() {
        return path2d.getCurrentPoint() == null
                || path2d.getBounds().isEmpty();
    }
}
