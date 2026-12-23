package android.content.res;

import android.graphics.BitmapFactory;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.VectorDrawable;
import android.util.DisplayMetrics;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.HashMap;
import java.util.Map;

/**
 * Harness shim: Resources backed by the real res/ tree on disk. Drawable
 * ids map to res/drawable files (vector XML rendered through the shim,
 * PNGs through ImageIO); raw ids map to res/raw files.
 */
public class Resources {

    private final DisplayMetrics displayMetrics = new DisplayMetrics();
    private final Configuration configuration = new Configuration();
    private Map<Integer, String> drawableNames;
    private Map<Integer, String> rawNames;
    private Map<Integer, String> mipmapNames;
    private File resDir;
    private Map<Integer, Drawable> drawableCache = new HashMap<Integer, Drawable>();

    public void mount(File resDir,
                      Map<Integer, String> drawableNames,
                      Map<Integer, String> rawNames,
                      Map<Integer, String> mipmapNames) {
        this.resDir = resDir;
        this.drawableNames = drawableNames;
        this.rawNames = rawNames;
        this.mipmapNames = mipmapNames;
    }

    public DisplayMetrics getDisplayMetrics() {
        return displayMetrics;
    }

    public Configuration getConfiguration() {
        return configuration;
    }

    public InputStream openRawResource(int id) throws IOException {
        String name = rawNames.get(id);
        if (name == null) {
            throw new IOException("no raw resource " + id);
        }
        File file = new File(resDir, "raw/" + name + ".png");
        if (!file.isFile()) {
            file = new File(resDir, "raw/" + name + ".xml");
        }
        return new FileInputStream(file);
    }

    public Drawable getDrawable(int id) {
        Drawable cached = drawableCache.get(id);
        if (cached != null) {
            return cached;
        }
        Drawable drawable = loadDrawable(id);
        if (drawable != null) {
            drawableCache.put(id, drawable);
        }
        return drawable;
    }

    private Drawable loadDrawable(int id) {
        String name = drawableNames != null ? drawableNames.get(id) : null;
        if (name != null) {
            File xml = new File(resDir, "drawable/" + name + ".xml");
            if (xml.exists()) {
                try {
                    String content = readFile(xml);
                    VectorDrawable drawable = VectorDrawable.parse(content);
                    drawable.scaleIntrinsics(displayMetrics.density);
                    return drawable;
                } catch (IOException ignored) {
                    return new ColorDrawable(0);
                }
            }
            File png = new File(resDir, "drawable/" + name + ".png");
            if (png.exists()) {
                return new android.graphics.drawable.BitmapDrawable(
                        BitmapFactory.decodeFile(png.getAbsolutePath()));
            }
            return new ColorDrawable(0);
        }
        String mipmap = mipmapNames != null ? mipmapNames.get(id) : null;
        if (mipmap != null) {
            File png = new File(mipmap);
            if (png.exists()) {
                return new android.graphics.drawable.BitmapDrawable(
                        BitmapFactory.decodeFile(png.getAbsolutePath()));
            }
        }
        return new ColorDrawable(0);
    }

    private static String readFile(File file) throws IOException {
        java.io.BufferedReader reader = new java.io.BufferedReader(
                new java.io.FileReader(file));
        StringBuilder out = new StringBuilder();
        String line;
        while ((line = reader.readLine()) != null) {
            out.append(line).append('\n');
        }
        reader.close();
        return out.toString();
    }
}
