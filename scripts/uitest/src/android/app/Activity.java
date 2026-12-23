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

    private Intent intent = new Intent();

    /** Harness shim: the activity's launch intent (tests can set it). */
    public void setIntent(Intent intent) {
        this.intent = intent;
    }

    public Intent getIntent() {
        return intent;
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

    protected void onResume() {
    }

    public String getPackageName() {
        return "org.fola.folamc";
    }

    public void requestPermissions(String[] permissions, int requestCode) {
        // (the harness auto-grants: onPermissionResult is fired by the test)
    }

    public void onRequestPermissionsResult(int requestCode, String[] permissions,
                                            int[] grantResults) {
    }

    public void startActivityForResult(Intent intent, int requestCode) {
    }

    public void startActivity(Intent intent) {
        // (the harness never opens another activity; the call is the
        // assertion that the flow reached the hand-off)
    }

    private boolean finishing;

    /** Harness shim: the real finish flag, false until finish() runs. */
    public boolean isFinishing() {
        return finishing;
    }

    public void finish() {
        finishing = true;
    }

    protected void onDestroy() {
    }

    @Override
    public ContentResolver getContentResolver() {
        return new ContentResolver();
    }
}
