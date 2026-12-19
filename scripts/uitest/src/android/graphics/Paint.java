package android.graphics;

/** Harness shim: Paint backed by java.awt for text metrics + fills. */
public class Paint {

    public static final int ANTI_ALIAS_FLAG = 1;

    private int color = 0xFF000000;
    private Style style = Style.FILL;
    private float textSizePx = 14f;
    private java.awt.Font font = new java.awt.Font("SansSerif", java.awt.Font.PLAIN, 14);
    private boolean antiAlias;

    public enum Style {
        FILL, STROKE, FILL_AND_STROKE
    }

    public Paint() {
    }

    public Paint(int flags) {
        this.antiAlias = (flags & ANTI_ALIAS_FLAG) != 0;
    }

    public void setColor(int color) {
        this.color = color;
        this.font = new java.awt.Font("SansSerif",
                (this.font.getStyle() == java.awt.Font.BOLD
                        ? java.awt.Font.BOLD : java.awt.Font.PLAIN),
                Math.max(1, Math.round(textSizePx)));
    }

    public int getColor() {
        return color;
    }

    public void setAlpha(int alpha) {
        this.color = (alpha << 24) | (color & 0xFFFFFF);
    }

    public void setARGB(int a, int r, int g, int b) {
        this.color = (a << 24) | (r << 16) | (g << 8) | b;
    }

    public void setStyle(Style style) {
        this.style = style;
    }

    public Style getStyle() {
        return style;
    }

    public void setTextSize(float px) {
        this.textSizePx = px;
        this.font = font.deriveFont(px);
    }

    public float getTextSize() {
        return textSizePx;
    }

    public void setAntiAlias(boolean on) {
        this.antiAlias = on;
    }

    public void setFakeBoldText(boolean bold) {
        this.font = font.deriveFont(bold ? java.awt.Font.BOLD : java.awt.Font.PLAIN);
    }

    public java.awt.Font awtFont() {
        return font;
    }

    public boolean isAntiAlias() {
        return antiAlias;
    }
}
