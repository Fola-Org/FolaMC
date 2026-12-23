package android.graphics.drawable;

import android.graphics.Canvas;
import android.graphics.Paint;

/** Harness shim: the rounded solid / stroked field the UI kit paints. */
public class GradientDrawable extends Drawable {

    public static final int OVAL = 1;
    public static final int RECTANGLE = 0;

    private int color = 0x00000000;
    private float radiusPx;
    private int strokeWidth = -1;
    private int strokeColor;
    private int shape = RECTANGLE;
    private int width = -1;
    private int height = -1;

    public GradientDrawable() {
    }

    public GradientDrawable(Orientation orientation, int[] colors) {
        if (colors != null && colors.length > 0) {
            this.color = colors[0];
        }
    }

    public enum Orientation {
        TOP_BOTTOM, LEFT_RIGHT, TL_BR
    }

    public void setColor(int color) {
        this.color = color;
    }

    public int getColor() {
        return color;
    }

    public void setCornerRadius(float radiusPx) {
        this.radiusPx = radiusPx;
    }

    public void setCornerRadii(float[] radiiPx) {
        // The per-corner form; the harness rounds with the first radius.
        setCornerRadius(radiiPx != null && radiiPx.length > 0 ? radiiPx[0] : 0f);
    }

    public void setStroke(int widthPx, int color) {
        this.strokeWidth = widthPx;
        this.strokeColor = color;
    }

    public void setShape(int shape) {
        this.shape = shape;
    }

    public int getShape() {
        return shape;
    }

    public void setSize(int width, int height) {
        this.width = width;
        this.height = height;
    }

    public int getIntrinsicWidth() {
        return width;
    }

    public int getIntrinsicHeight() {
        return height;
    }

    @Override
    public void draw(Canvas canvas) {
        Paint paint = new Paint();
        paint.setColor(color);
        android.graphics.Rect b = getBounds();
        if (shape == OVAL) {
            canvas.drawCircle(
                    (b.left + b.right) / 2f, (b.top + b.bottom) / 2f,
                    Math.min(b.width(), b.height()) / 2f, paint);
        } else if (radiusPx <= 0) {
            canvas.drawRect(b.left, b.top, b.right, b.bottom, paint);
        } else {
            canvas.drawRoundRect(b.left, b.top, b.right, b.bottom,
                    radiusPx, radiusPx, paint);
        }
        if (strokeWidth >= 0) {
            paint.setColor(strokeColor);
            paint.setStyle(Paint.Style.STROKE);
            canvas.drawRoundRect(b.left, b.top, b.right, b.bottom,
                    radiusPx, radiusPx, paint);
        }
    }
}
