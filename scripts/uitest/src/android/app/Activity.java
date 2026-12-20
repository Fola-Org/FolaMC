package android.app;

import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.res.Resources;
import android.os.Bundle;
import android.view.View;

/** Harness shim: the activity the launcher screens build under. */
public abstract class Activity extends Context {

    private View content;
    private Resources resources;

    public void setResources(Resources resources) {
        this.resources = resources;
    }

    @Override
    public Resources getResources() {
        return resources;
    }

    public void setContentView(View view) {
        this.content = view;
    }

    public View contentView() {
        return content;
    }

    protected void onCreate(Bundle savedInstanceState) {
    }


    public static final int RESULT_OK = -1;

    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
    }

    public void onBackPressed() {
    }

    public void onConfigurationChanged(android.content.res.Configuration newConfig) {
    }

    public void startActivityForResult(Intent intent, int requestCode) {
    }

    @Override
    public ContentResolver getContentResolver() {
        return new ContentResolver();
    }
}
