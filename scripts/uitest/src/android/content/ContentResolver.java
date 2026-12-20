package android.content;

import java.io.InputStream;

/** Harness shim: no document URIs in renders. */
public class ContentResolver {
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
