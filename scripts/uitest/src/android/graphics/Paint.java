package android.graphics;

/** Harness shim: Paint backed by java.awt for text metrics + fills. */
public class Paint {

    public static final int ANTI_ALIAS_FLAG = 1;

    private int color = 0xFF000000;
    private Style style = Style.FILL;
    private float textSizePx = 14f;
    private java.awt.Font font = new java.awt.Font("SansSerif", java.awt.Font.PLAIN, 14);
    private boolean antiAlias;
    private float strokeWidth = 1.5f;
    private Cap cap = Cap.BUTT;
    private Join join = Join.MITER;

    public enum Style {
        FILL, STROKE, FILL_AND_STROKE
    }

    /** Stroke end caps (maps onto java.awt.BasicStroke caps). */
    public enum Cap {
        BUTT, ROUND, SQUARE
    }

    /** Stroke joins (maps onto java.awt.BasicStroke joins). */
    public enum Join {
        MITER, ROUND, BEVEL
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

    public void setStrokeWidth(float width) {
        this.strokeWidth = Math.max(0f, width);
    }

    public float getStrokeWidth() {
        return strokeWidth;
    }

    public void setStrokeCap(Cap cap) {
        this.cap = cap == null ? Cap.BUTT : cap;
    }

    public Cap getStrokeCap() {
        return cap;
    }

    public void setStrokeJoin(Join join) {
        this.join = join == null ? Join.MITER : join;
    }

    public Join getStrokeJoin() {
        return join;
    }

    /** The awt stroke for the current width/cap/join (Canvas.apply). */
    public java.awt.BasicStroke awtStroke() {
        int awtCap = cap == Cap.ROUND ? java.awt.BasicStroke.CAP_ROUND
                : cap == Cap.SQUARE ? java.awt.BasicStroke.CAP_SQUARE
                : java.awt.BasicStroke.CAP_BUTT;
        int awtJoin = join == Join.ROUND ? java.awt.BasicStroke.JOIN_ROUND
                : join == Join.BEVEL ? java.awt.BasicStroke.JOIN_BEVEL
                : java.awt.BasicStroke.JOIN_MITER;
        return new java.awt.BasicStroke(Math.max(0.25f, strokeWidth), awtCap, awtJoin);
    }

    public void setColorFilter(ColorFilter filter) {
        // The harness paints colors directly; filters are a no-op.
    }

    public java.awt.Font awtFont() {
        return font;
    }

    public boolean isAntiAlias() {
        return antiAlias;
    }
}
