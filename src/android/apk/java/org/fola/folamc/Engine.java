package org.fola.folamc;

/**
 * Bridge into the native FolaMC mobile Java engine
 * (libfolamc_mobile.so, built from src/android/lib/mobile-java).
 *
 * The two methods below bind to the #[no_mangle] JNI shims in
 * src/android/lib/mobile-java/src/jni.rs — keep the class name and the
 * package in sync with those symbol names
 * (Java_org_fola_folamc_Engine_nativeVersion / …_nativeProbe).
 */
public final class Engine {

    static {
        System.loadLibrary("folamc_mobile");
    }

    private Engine() {
    }

    /** One-line engine version, e.g. {@code "0.1.0 (P0 pipeline model)"}. */
    public static native String nativeVersion();

    /** Multi-line probe report: catalog mapping, renderers, JVM defaults. */
    public static native String nativeProbe();
}
