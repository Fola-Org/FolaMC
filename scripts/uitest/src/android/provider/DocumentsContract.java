package android.provider;

import android.net.Uri;

/** Harness shim: no document trees in renders. */
public final class DocumentsContract {

    public static final class Document {
        public static final String COLUMN_DOCUMENT_ID = "document_id";
        public static final String COLUMN_DISPLAY_NAME = "display_name";
        public static final String COLUMN_MIME_TYPE = "mime_type";
        public static final String MIME_TYPE_DIR = "vnd.android.document/directory";
    }

    private DocumentsContract() {
    }

    public static String getTreeDocumentId(Uri uri) {
        return null;
    }

    public static Uri buildChildDocumentsUriUsingTree(Uri treeUri, String parentDocumentId) {
        return null;
    }

    public static Uri buildDocumentUriUsingTree(Uri treeUri, String documentId) {
        return null;
    }
}
