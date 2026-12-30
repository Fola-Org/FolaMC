package android.content.pm;

import android.content.Intent;

/** Harness shim. */
public class PackageManager {

    public PackageInstaller getPackageInstaller() {
        return new PackageInstaller();
    }

    public Intent getLaunchIntentForPackage(String packageName) {
        // (the harness has no other app: the not-installed branch renders)
        return null;
    }
}
