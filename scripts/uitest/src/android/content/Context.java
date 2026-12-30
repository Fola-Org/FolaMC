package android.content;

import android.content.res.Resources;

import java.io.File;

/** Harness shim: the base the Activity and views run on. */
public abstract class Context {

    public File getCacheDir() {
        return new File(System.getProperty("java.io.tmpdir"), "folamc-uitest-cache");
    }


    public abstract Resources getResources();

    public File getFilesDir() {
        return new File(System.getProperty("java.io.tmpdir"), "folamc-uitest");
    }

    /** Harness shim: the app-storage fallback root. */
    public File getExternalFilesDir(java.io.File type) {
        return new File(System.getProperty("java.io.tmpdir"), "folamc-uitest-external");
    }

    public ContentResolver getContentResolver() {
        return new ContentResolver();
    }

    public Context getApplicationContext() {
        return this;
    }

    public static final String CLIPBOARD_SERVICE = "clipboard";

    public Object getSystemService(String name) {
        // The harness has no platform services; callers guard with null.
        return null;
    }

    public android.content.pm.PackageManager getPackageManager() {
        return new android.content.pm.PackageManager();
    }

    public Intent registerReceiver(android.content.BroadcastReceiver receiver,
            android.content.IntentFilter filter) {
        // (the harness delivers no broadcasts)
        return null;
    }

    public void unregisterReceiver(android.content.BroadcastReceiver receiver) {
    }
}
