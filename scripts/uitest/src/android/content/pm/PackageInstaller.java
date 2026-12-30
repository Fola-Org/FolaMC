package android.content.pm;

import android.content.Intent;
import android.content.IntentSender;

import java.io.IOException;
import java.io.OutputStream;

/** Harness shim: Android's package installer, enough of it for the
 * Rust-engine APK hand-off (the harness never really installs). */
public class PackageInstaller {

    public static final String EXTRA_STATUS = "android.content.pm.extra.STATUS";
    public static final String EXTRA_STATUS_MESSAGE =
            "android.content.pm.extra.STATUS_MESSAGE";
    public static final int STATUS_PENDING_USER_ACTION = 1;
    public static final int STATUS_SUCCESS = 0;
    public static final int STATUS_FAILURE = -1;

    public int createSession(SessionParams params) {
        return 1;
    }

    public Session openSession(int sessionId) {
        return new Session();
    }

    /** Harness shim. */
    public static class SessionParams {

        public static final int MODE_FULL_INSTALL = 1;

        public SessionParams(int mode) {
        }
    }

    /** Harness shim. */
    public static class Session {

        public OutputStream openWrite(String name, long offsetBytes, long lengthBytes)
                throws IOException {
            return new OutputStream() {
                @Override
                public void write(int b) {
                    // (the harness writes nowhere)
                }
            };
        }

        public void fsync(OutputStream out) throws IOException {
        }

        public void commit(IntentSender statusReceiver) {
        }

        public void close() {
        }
    }
}
