package android.graphics;

/** Harness shim: Bitmap backed by an int ARGB buffer. */
public class Bitmap {

    /** Harness shim: the config enum (only the 8888 the app uses). */
    public static final class Config {
        public static final Config ARGB_8888 = new Config();

        private Config() {
        }
    }

    private final int width;
    private final int height;
    private final int[] pixels;
    /** Render-side cache: once created, edits through a Canvas land here
     *  and later draws read the same image (ShapeDeco's stamp pass). */
    private java.awt.image.BufferedImage cachedImage;

    public Bitmap(int width, int height) {
        this.width = width;
        this.height = height;
        this.pixels = new int[Math.max(1, width * height)];
    }

    public static Bitmap createBitmap(int width, int height) {
        return new Bitmap(width, height);
    }

    public static Bitmap createBitmap(int width, int height, Config config) {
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
        cachedImage = null;
    }

    public int[] buffer() {
        return pixels;
    }

    public void eraseColor(int color) {
        java.util.Arrays.fill(pixels, color);
        cachedImage = null;
    }

    public static android.graphics.Bitmap fromImage(java.awt.image.BufferedImage image) {
        Bitmap bitmap = new Bitmap(image.getWidth(), image.getHeight());
        image.getRGB(0, 0, bitmap.width, bitmap.height,
                bitmap.pixels, 0, bitmap.width);
        return bitmap;
    }

    public java.awt.image.BufferedImage toImage() {
        if (cachedImage == null) {
            cachedImage = new java.awt.image.BufferedImage(
                    width, height, java.awt.image.BufferedImage.TYPE_INT_ARGB);
            cachedImage.setRGB(0, 0, width, height, pixels, 0, width);
        }
        return cachedImage;
    }
}
