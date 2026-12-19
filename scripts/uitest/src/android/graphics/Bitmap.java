package android.graphics;

/** Harness shim: Bitmap backed by an int ARGB buffer. */
public class Bitmap {

    private final int width;
    private final int height;
    private final int[] pixels;

    public Bitmap(int width, int height) {
        this.width = width;
        this.height = height;
        this.pixels = new int[Math.max(1, width * height)];
    }

    public static Bitmap createBitmap(int width, int height) {
        return new Bitmap(width, height);
    }

    public int getWidth() {
        return width;
    }

    public int getHeight() {
        return height;
    }

    public int getPixel(int x, int y) {
        return pixels[y * width + x];
    }

    public void getPixels(int[] out, int offset, int stride,
                          int x, int y, int w, int h) {
        for (int row = 0; row < h; row++) {
            System.arraycopy(pixels, (y + row) * width + x,
                    out, offset + row * stride, w);
        }
    }

    public void setPixels(int[] in, int offset, int stride,
                          int x, int y, int w, int h) {
        for (int row = 0; row < h; row++) {
            System.arraycopy(in, offset + row * stride,
                    pixels, (y + row) * width + x, w);
        }
    }

    public int[] buffer() {
        return pixels;
    }

    public void eraseColor(int color) {
        java.util.Arrays.fill(pixels, color);
    }

    public static android.graphics.Bitmap fromImage(java.awt.image.BufferedImage image) {
        Bitmap bitmap = new Bitmap(image.getWidth(), image.getHeight());
        image.getRGB(0, 0, bitmap.width, bitmap.height,
                bitmap.pixels, 0, bitmap.width);
        return bitmap;
    }

    public java.awt.image.BufferedImage toImage() {
        java.awt.image.BufferedImage image = new java.awt.image.BufferedImage(
                width, height, java.awt.image.BufferedImage.TYPE_INT_ARGB);
        image.setRGB(0, 0, width, height, pixels, 0, width);
        return image;
    }
}
