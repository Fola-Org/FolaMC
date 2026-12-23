package android;

/** Harness shim: the manifest permission constants the storage flow uses. */
public final class Manifest {

    public static final class permission {
        public static final String WRITE_EXTERNAL_STORAGE =
                "android.permission.WRITE_EXTERNAL_STORAGE";
        public static final String READ_EXTERNAL_STORAGE =
                "android.permission.READ_EXTERNAL_STORAGE";
    }

    private Manifest() {
    }
}
