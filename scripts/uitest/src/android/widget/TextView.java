package android.widget;

import android.content.Context;
import android.view.View;
import android.graphics.Canvas;
import android.graphics.Typeface;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.ViewGroup;

import java.awt.Font;
import java.awt.FontMetrics;
import java.awt.image.BufferedImage;

/**
 * Harness shim: TextView with java2d word-wrap + the styling surface the
 * launcher's type scale uses.
 */
public class TextView extends View {

    private static final int HORIZONTAL_GRAVITY_MASK = 7;

    private CharSequence text = "";
    private int textColor = 0xFF000000;
    private float textSizePx = 14f;
    private Typeface typeface = Typeface.DEFAULT;
    private int gravity = Gravity.START | Gravity.TOP;
    private boolean singleLine;
    private boolean allCaps;
    private int maxLines = Integer.MAX_VALUE;
    private int minLines;
    private int maxWidthPx = Integer.MAX_VALUE;
    private float letterSpacing = 0f;
    private float lineSpacingExtra = 0f;
    private float lineSpacingMultiplier = 1f;
    private CharSequence hint;
    private int hintColor = 0xFF888888;
    private android.text.TextUtils.TruncateAt truncateAt;

    private String[] wrapped = new String[0];

    public TextView(Context context) {
        super(context);
    }

    // ── styling ────────────────────────────────────────────────────────

    public void setText(CharSequence value) {
        this.text = value == null ? "" : value;
        this.wrapped = new String[0];
    }

    public CharSequence getText() {
        return text;
    }

    public String textString() {
        return text.toString();
    }

    public void setTextColor(int color) {
        this.textColor = color;
    }

    public void setTextSize(float sizeSp) {
        // Android treats the single-arg overload as scaled pixels (sp).
        this.textSizePx = sizeSp * getResources().getDisplayMetrics().scaledDensity;
        this.wrapped = new String[0];
    }

    public void setTextSize(int unit, float size) {
        this.textSizePx = TypedValue.applyDimension(unit, size,
                getResources().getDisplayMetrics());
        this.wrapped = new String[0];
    }

    public float getTextSizePx() {
        return textSizePx;
    }

    public void setTypeface(Typeface typeface) {
        this.typeface = typeface == null ? Typeface.DEFAULT : typeface;
        this.wrapped = new String[0];
    }

    public void setTypeface(Typeface typeface, int style) {
        this.typeface = style == android.graphics.Typeface.BOLD
                ? Typeface.DEFAULT_BOLD
                : typeface == null ? Typeface.DEFAULT : typeface;
        this.wrapped = new String[0];
    }

    public void setGravity(int gravity) {
        this.gravity = gravity;
    }

    public int getGravity() {
        return gravity;
    }

    public void setSingleLine(boolean singleLine) {
        this.singleLine = singleLine;
        this.wrapped = new String[0];
    }

    public void setAllCaps(boolean allCaps) {
        this.allCaps = allCaps;
        this.wrapped = new String[0];
    }

    public void setCompoundDrawablesWithIntrinsicBounds(
            android.graphics.drawable.Drawable left,
            android.graphics.drawable.Drawable top,
            android.graphics.drawable.Drawable right,
            android.graphics.drawable.Drawable bottom) {
        // The harness paints plain text; compound glyphs are approximated
        // by nothing (the button still reads by its label).
    }

    public void setCompoundDrawablesRelativeWithIntrinsicBounds(
            android.graphics.drawable.Drawable left,
            android.graphics.drawable.Drawable top,
            android.graphics.drawable.Drawable right,
            android.graphics.drawable.Drawable bottom) {
    }

    public void setCompoundDrawablesRelativeWithIntrinsicBounds(
            int left, int top, int right, int bottom) {
    }

    public void setCompoundDrawablePadding(int pad) {
    }

    public void setMaxLines(int maxLines) {
        this.maxLines = maxLines;
    }

    public void setMinLines(int minLines) {
        this.minLines = minLines;
    }

    public void setMaxWidth(int maxWidthPx) {
        this.maxWidthPx = maxWidthPx;
        this.wrapped = new String[0];
    }

    public int getLineHeight() {
        return Math.round(textSizePx * 1.35f);
    }

    public void setLetterSpacing(float em) {
        this.letterSpacing = em;
        this.wrapped = new String[0];
    }

    public void setLineSpacing(float add, float multiplier) {
        this.lineSpacingExtra = add;
        this.lineSpacingMultiplier = multiplier;
        this.wrapped = new String[0];
    }

    public void setEllipsize(TextUtils.TruncateAt where) {
        this.truncateAt = where;
        this.wrapped = new String[0];
    }

    public void setHint(CharSequence hint) {
        this.hint = hint;
        this.wrapped = new String[0];
    }

    public void setHintTextColor(int color) {
        this.hintColor = color;
    }

    public void setMinimumWidth(int minWidth) {
        this.minWidth = minWidth;
    }

    public void setMinimumHeight(int minHeight) {
        this.minHeight = minHeight;
    }

    @Override
    protected void onPaddingChanged() {
        this.wrapped = new String[0];
    }

    // ── text layout ────────────────────────────────────────────────────

    Font font() {
        int style = typeface.bold ? Font.BOLD : Font.PLAIN;
        return new Font(typeface.family, style, Math.max(1, Math.round(textSizePx)));
    }

    static FontMetrics metrics(Font font) {
        return new BufferedImage(1, 1, BufferedImage.TYPE_INT_ARGB)
                .createGraphics().getFontMetrics(font);
    }

    float lineHeight() {
        return metrics(font()).getHeight() * lineSpacingMultiplier
                + lineSpacingExtra;
    }

    private String displayText() {
        String source = text.length() > 0 ? text.toString()
                : hint != null ? hint.toString() : "";
        return allCaps ? source.toUpperCase() : source;
    }

    /** The END truncation the real framework paints: cut to fit + "…". */
    private static String ellipsize(String source, FontMetrics m, float limit) {
        if (m.stringWidth(source) <= limit) {
            return source;
        }
        String ellipsis = "\u2026";
        String candidate = source;
        while (candidate.length() > 1
                && m.stringWidth(candidate + ellipsis) > limit) {
            candidate = candidate.substring(0, candidate.length() - 1);
        }
        return candidate + ellipsis;
    }

    String[] wrap(int availablePx) {
        if (wrapped.length > 0) {
            return wrapped;
        }
        String source = displayText();
        if (source.isEmpty()) {
            return new String[]{""};
        }
        FontMetrics m = metrics(font());
        float limit = Math.max(8, availablePx
                - letterSpacing * source.length() * textSizePx * 0.25f);
        if (singleLine || availablePx <= 0) {
            wrapped = new String[]{singleLine && truncateAt != null
                    ? ellipsize(source, m, limit) : source};
            return wrapped;
        }
        String[] words = source.split(" ", -1);
        java.util.List<String> lines = new java.util.ArrayList<String>();
        StringBuilder current = new StringBuilder();
        for (String word : words) {
            String candidate = current.length() == 0 ? word
                    : current + " " + word;
            if (m.stringWidth(candidate) <= limit
                    || current.length() == 0) {
                current.setLength(0);
                current.append(candidate);
            } else {
                lines.add(current.toString());
                current.setLength(0);
                current.append(word);
            }
            if (lines.size() >= maxLines) {
                break;
            }
        }
        if (current.length() > 0 && lines.size() < maxLines) {
            lines.add(current.toString());
        } else if (current.length() > 0) {
            String last = lines.get(lines.size() - 1);
            lines.set(lines.size() - 1, last + "\u2026");
        }
        if (lines.isEmpty()) {
            lines.add(source);
        }
        while (lines.size() < minLines) {
            lines.add("");
        }
        wrapped = lines.toArray(new String[0]);
        return wrapped;
    }

    // ── measure ────────────────────────────────────────────────────────

    private int lastMeasuredWidth = -1;

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int wMode = MeasureSpec.getMode(widthSpec);
        int wSize = MeasureSpec.getSize(widthSpec);
        int hMode = MeasureSpec.getMode(heightSpec);
        int hSize = MeasureSpec.getSize(heightSpec);

        int hpad = getHorizontalPadding();
        int vpad = getVerticalPadding();

        // Android re-wraps on every measure; the cache is per-width only.
        int widthKey = wMode == MeasureSpec.EXACTLY || wMode == MeasureSpec.AT_MOST
                ? wSize - hpad : Integer.MIN_VALUE;
        if (widthKey != lastMeasuredWidth) {
            wrapped = new String[0];
            lastMeasuredWidth = widthKey;
        }

        int width;
        if (wMode == MeasureSpec.EXACTLY) {
            width = wSize;
            wrap(wSize - hpad);
        } else {
            FontMetrics m = metrics(font());
            int natural = 0;
            for (String line : displayText().split("\n")) {
                // Ceil so the wrap limit never under-runs the drawn width.
                natural = Math.max(natural,
                        (int) Math.ceil(m.stringWidth(line)));
            }
            natural += Math.round(letterSpacing * textSizePx
                    * displayText().length());
            if (maxWidthPx < Integer.MAX_VALUE) {
                natural = Math.min(natural, maxWidthPx);
            }
            natural += hpad;
            width = wMode == MeasureSpec.AT_MOST
                    ? Math.min(natural, Math.max(0, wSize)) : natural;
            wrap(width - hpad);
        }

        float lineH = lineHeight();
        int naturalHeight = (int) Math.ceil(lineH * wrapped.length) + vpad;
        int height = naturalHeight;
        if (hMode == MeasureSpec.EXACTLY) {
            height = hSize;
        } else if (hMode == MeasureSpec.AT_MOST) {
            height = Math.min(naturalHeight, Math.max(0, hSize));
        }
        height = Math.max(height, minHeight);
        setMeasuredDimension(width, height);
    }

    // ── draw ───────────────────────────────────────────────────────────

    @Override
    protected void onDraw(Canvas canvas) {
        String[] lines = wrap(getWidth() - getHorizontalPadding());
        if (lines.length == 0) {
            return;
        }
        FontMetrics m = metrics(font());
        canvas.awt().setFont(font());

        int availableW = getWidth() - getHorizontalPadding();
        int availableH = getHeight() - getVerticalPadding();
        float contentH = lineHeight() * lines.length;
        float vPad = getVerticalPadding();
        float top = vPad;
        if ((gravity & Gravity.CENTER_VERTICAL) != 0 && availableH > contentH) {
            top = vPad + (availableH - contentH) / 2f;
        }

        boolean emptyBody = text.length() == 0 && hint != null
                && hint.length() > 0;
        int color = emptyBody ? hintColor : textColor;

        for (int i = 0; i < lines.length; i++) {
            String line = lines[i];
            float w = m.stringWidth(line);
            float x = getPaddingLeft();
            int horizontal = gravity & Gravity.HORIZONTAL_GRAVITY_MASK;
            if (horizontal == Gravity.CENTER_HORIZONTAL) {
                x += Math.max(0, (availableW - w) / 2f);
            } else if (horizontal == Gravity.RIGHT || horizontal == Gravity.END) {
                x += Math.max(0, availableW - w);
            }
            float baseline = top + i * lineHeight() + m.getAscent();
            canvas.awt().setColor(new java.awt.Color(color, true));
            if (letterSpacing > 0) {
                float pen = x;
                for (char c : line.toCharArray()) {
                    canvas.awt().drawString(String.valueOf(c), pen, baseline);
                    pen += m.stringWidth(String.valueOf(c))
                            + letterSpacing * textSizePx;
                }
            } else {
                canvas.awt().drawString(line, x, baseline);
            }
        }
    }
}
