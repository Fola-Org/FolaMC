package android.widget;

import android.content.Context;
import android.view.View;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.drawable.Drawable;
import android.view.Gravity;

/** Harness shim: ImageView rendering the resource drawable, tinted. */
public class ImageView extends View {

    public enum ScaleType {
        CENTER, CENTER_CROP, CENTER_INSIDE, FIT_XY, FIT_CENTER
    }

    private Drawable drawable;
    private int tint = 0;
    private ScaleType scaleType = ScaleType.FIT_CENTER;

    public ImageView(Context context) {
        super(context);
    }

    public void setImageResource(int res) {
        this.drawable = getResources().getDrawable(res);
    }

    public void setImageDrawable(Drawable drawable) {
        this.drawable = drawable;
    }

    public void setImageBitmap(android.graphics.Bitmap bitmap) {
        this.drawable = bitmap == null
                ? null : new android.graphics.drawable.BitmapDrawable(bitmap);
    }

    public void setColorFilter(int color) {
        this.tint = color;
    }

    public void setColorFilter(android.graphics.PorterDuffColorFilter filter) {
        this.tint = 0; // (null clears the tint on the device)
    }

    public void setScaleType(ScaleType type) {
        this.scaleType = type;
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int wMode = MeasureSpec.getMode(widthSpec);
        int wSize = MeasureSpec.getSize(widthSpec);
        int hMode = MeasureSpec.getMode(heightSpec);
        int hSize = MeasureSpec.getSize(heightSpec);
        int natural = drawable != null
                ? Math.max(drawable.getIntrinsicWidth(),
                        drawable.getIntrinsicHeight()) : 48;
        int width = wMode == MeasureSpec.EXACTLY ? wSize
                : wMode == MeasureSpec.AT_MOST ? Math.min(natural, Math.max(0, wSize))
                : natural;
        int height = hMode == MeasureSpec.EXACTLY ? hSize
                : hMode == MeasureSpec.AT_MOST ? Math.min(natural, Math.max(0, hSize))
                : natural;
        setMeasuredDimension(width, height);
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (drawable == null) {
            return;
        }
        if (tint != 0 && drawable instanceof android.graphics.drawable.VectorDrawable) {
            ((android.graphics.drawable.VectorDrawable) drawable).setTintFromFilter(tint);
        }
        drawable.setBounds(0, 0, getWidth(), getHeight());
        drawable.draw(canvas);
    }
}
