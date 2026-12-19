package android.graphics.drawable;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;

/** Harness shim: draws a Bitmap into the bounds. */
public class BitmapDrawable extends Drawable {

    private final Bitmap bitmap;

    public BitmapDrawable(Bitmap bitmap) {
        this.bitmap = bitmap;
    }

    public Bitmap getBitmap() {
        return bitmap;
    }

    @Override
    public void draw(Canvas canvas) {
        if (bitmap == null) {
            return;
        }
        android.graphics.Rect b = getBounds();
        canvas.awt().drawImage(bitmap.toImage(), b.left, b.top,
                b.width(), b.height(), null);
    }
}
