package android.graphics.drawable;

import android.content.res.ColorStateList;
import android.graphics.Canvas;

/** Harness shim: renders the content drawable (ripple states skipped). */
public class RippleDrawable extends Drawable {

    private final Drawable content;
    private final Drawable mask;

    public RippleDrawable(ColorStateList color, Drawable content, Drawable mask) {
        this.content = content;
        this.mask = mask;
    }

    public Drawable getContent() {
        return content;
    }

    @Override
    public void draw(Canvas canvas) {
        if (content != null) {
            content.setBounds(getBounds());
            content.draw(canvas);
        }
    }
}
