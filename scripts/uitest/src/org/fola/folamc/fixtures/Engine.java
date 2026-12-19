package org.fola.folamc;

/** Harness fixture: the mobile engine probe. */
public final class Engine {

    private Engine() {
    }

    public static String nativeVersion() {
        return "0.3.2_1a";
    }

    public static String nativeProbe() {
        return "OpenGLES 3.2 available\n8 cores \u00b7 7.4 GB usable";
    }
}
