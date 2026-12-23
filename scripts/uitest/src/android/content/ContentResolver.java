package android.content;

import java.io.InputStream;
import java.io.OutputStream;

/** Harness shim: no document URIs in renders. */
public class ContentResolver {
    public OutputStream openOutputStream(android.net.Uri uri, String mode)
            throws java.io.IOException {
        return new java.io.FileOutputStream(java.io.File.createTempFile(
                "folamc-uitest-out", ".bin"));
    }

    public InputStream openInputStream(android.net.Uri uri) {
        return null;
    }

    public android.database.Cursor query(android.net.Uri uri,
                                         String[] projection, String selection,
                                         String[] selectionArgs, String sortOrder) {
        return null;
    }

    public String getType(android.net.Uri uri) {
        return null;
    }
}
