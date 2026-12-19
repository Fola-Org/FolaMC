package android.graphics;

import java.io.IOException;
import java.io.InputStream;

/** Harness shim: decode from streams/files via ImageIO. */
public final class BitmapFactory {

    private BitmapFactory() {
    }

    public static Bitmap decodeStream(InputStream input) {
        if (input == null) {
            return null;
        }
        try {
            java.awt.image.BufferedImage image =
                    javax.imageio.ImageIO.read(input);
            return image == null ? null : Bitmap.fromImage(image);
        } catch (IOException e) {
            return null;
        }
    }

    public static Bitmap decodeFile(String path) {
        try {
            java.awt.image.BufferedImage image =
                    javax.imageio.ImageIO.read(new java.io.File(path));
            return image == null ? null : Bitmap.fromImage(image);
        } catch (IOException e) {
            return null;
        }
    }
}
