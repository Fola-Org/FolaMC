package org.fola.folamc;

/**
 * Harness fixture: the game shell's class token (InstanceDetailsView
 * builds its launch intent against it). The real activity needs the
 * native engine; the harness never opens it.
 */
public final class GameActivity {

    private GameActivity() {
    }

    public static final String EXTRA_REL = "rel";
}
