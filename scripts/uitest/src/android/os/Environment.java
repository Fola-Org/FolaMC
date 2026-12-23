package android.os;

import java.io.File;

/** Harness shim: the shared-storage root and the All-files-access flag. */
public class Environment {

    /** /storage/emulated/0 — the harness maps it into the temp tree. */
    public static File getExternalStorageDirectory() {
        return new File(System.getProperty("java.io.tmpdir"), "folamc-uitest-sdcard");
    }

    /** The harness reports the grant ON so the gate never blocks renders. */
    public static boolean isExternalStorageManager() {
        return true;
    }
}
