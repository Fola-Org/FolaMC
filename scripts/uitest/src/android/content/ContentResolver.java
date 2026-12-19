package android.content;

import java.io.InputStream;

/** Harness shim: no document URIs in renders. */
public class ContentResolver {
    public InputStream openInputStream(android.net.Uri uri) {
        return null;
    }
}
