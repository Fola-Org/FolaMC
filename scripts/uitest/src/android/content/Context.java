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

    public ContentResolver getContentResolver() {
        return new ContentResolver();
    }

    public Context getApplicationContext() {
        return this;
    }
}
