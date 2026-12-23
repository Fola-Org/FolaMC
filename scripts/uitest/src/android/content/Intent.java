package android.content;

/** Harness shim. */
public class Intent {
    public static final String ACTION_OPEN_DOCUMENT = "android.intent.action.OPEN_DOCUMENT";
    public static final String ACTION_OPEN_DOCUMENT_TREE =
            "android.intent.action.OPEN_DOCUMENT_TREE";
    public static final String CATEGORY_OPENABLE = "android.intent.category.OPENABLE";
    public static final String EXTRA_ALLOW_MULTIPLE = "android.intent.extra.ALLOW_MULTIPLE";
    public static final String ACTION_CREATE_DOCUMENT = "android.intent.action.CREATE_DOCUMENT";
    public static final String EXTRA_TITLE = "android.intent.extra.TITLE";
    public static final String EXTRA_MIME_TYPES = "android.intent.extra.MIME_TYPES";

    public Intent() {
    }

    public Intent(String action) {
    }

    public Intent(String action, android.net.Uri uri) {
    }

    public Intent(android.content.Context packageContext, Class<?> cls) {
        this.target = cls;
    }

    private Class<?> target;
    private String stringExtra;
    private String stringKey;

    public Intent putExtra(String name, String[] value) {
        return this;
    }

    public Intent putExtra(String name, String value) {
        this.stringKey = name;
        this.stringExtra = value;
        return this;
    }

    public Intent putExtra(String name, boolean value) {
        return this;
    }

    public String getStringExtra(String name) {
        return stringKey != null && stringKey.equals(name) ? stringExtra : null;
    }

    public Class<?> getTarget() {
        return target;
    }

    public Intent addCategory(String category) {
        return this;
    }

    public Intent setType(String type) {
        return this;
    }

    public android.net.Uri getData() {
        return null;
    }

    public ClipData getClipData() {
        return null;
    }
}
