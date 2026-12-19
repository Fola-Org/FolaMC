package android.graphics.drawable;

import android.graphics.Canvas;
import android.graphics.Paint;

/** Harness shim. */
public class ColorDrawable extends Drawable {

    private int color;

    public ColorDrawable(int color) {
        this.color = color;
    }

    @Override
    public void draw(Canvas canvas) {
        Paint paint = new Paint();
        paint.setColor(color);
        android.graphics.Rect b = getBounds();
        canvas.drawRect(b.left, b.top, b.right, b.bottom, paint);
    }
}
