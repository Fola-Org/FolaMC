package android.graphics;

import java.io.IOException;
import java.io.InputStream;

/** Harness shim: decode from streams/files via ImageIO. */
public final class BitmapFactory {

    private BitmapFactory() {
    }

    /** Harness shim: resources are not bundled — returns null (callers
     * fall back to their placeholder art), matching the platform's
     * contract for a missing bitmap. */
    public static Bitmap decodeResource(android.content.res.Resources res, int id) {
        return null;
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
