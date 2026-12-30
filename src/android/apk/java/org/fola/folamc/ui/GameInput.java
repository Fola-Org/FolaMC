package org.fola.folamc.ui;

import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.KeyEvent;
import android.view.MotionEvent;

import org.fola.folamc.Launcher;

/**
 * The game's input path: one place that turns Android's touch, mouse and
 * key events into the engine's input calls ({@link Launcher#gameSendMotion}
 * and friends). The engine's GL bridge does the translation — a virtual
 * cursor, tap = left click, long press = right click, two fingers =
 * scroll — so this class only reports what the fingers and keys did, in
 * surface pixels and with the time the gesture started.
 *
 * <p>A press is "ticked" every {@link #TICK_MS} while the first finger is
 * down, which is how the bridge learns that a long press happened without
 * the finger moving.</p>
 */
public final class GameInput {

    /** Pointer actions, as the engine numbers them. */
    public static final int DOWN = 0;
    public static final int MOVE = 1;
    public static final int UP = 2;
    /** The periodic "still pressed" tick. */
    public static final int TICK = 3;
    public static final int CANCEL = 4;

    private static final int TICK_MS = 90;
    private static final int MAX_POINTER = 1;

    private static GameInput instance;

    private final Handler handler = new Handler(Looper.getMainLooper());
    private boolean pressing;
    private float pressX;
    private float pressY;
    /** True while the game holds the mouse (polled by the activity). */
    public volatile boolean captured;

    private final Runnable tick = new Runnable() {
        @Override
        public void run() {
            if (!pressing) {
                return;
            }
            send(TICK, 0, pressX, pressY);
            handler.postDelayed(this, TICK_MS);
        }
    };

    private GameInput() {}

    public static GameInput get() {
        if (instance == null) {
            instance = new GameInput();
        }
        return instance;
    }

    /** A touch or mouse event on the game surface; true when consumed. */
    public boolean touch(MotionEvent event) {
        long now = SystemClock.uptimeMillis();
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN: {
                if (isMouse(event)) {
                    mouseButtons(event, 1, now);
                    return true;
                }
                pressX = event.getX();
                pressY = event.getY();
                startPress();
                send(DOWN, 0, pressX, pressY);
                return true;
            }
            case MotionEvent.ACTION_POINTER_DOWN: {
                int index = event.getActionIndex();
                int pointer = event.getPointerId(index);
                if (pointer <= MAX_POINTER) {
                    send(DOWN, pointer, event.getX(index), event.getY(index));
                }
                return true;
            }
            case MotionEvent.ACTION_MOVE: {
                if (isMouse(event)) {
                    Launcher.gameSendHover(event.getX(), event.getY());
                    return true;
                }
                for (int i = 0; i < event.getPointerCount(); i++) {
                    int pointer = event.getPointerId(i);
                    if (pointer > MAX_POINTER) {
                        continue;
                    }
                    float x = event.getX(i);
                    float y = event.getY(i);
                    if (pointer == 0) {
                        pressX = x;
                        pressY = y;
                    }
                    send(MOVE, pointer, x, y);
                }
                return true;
            }
            case MotionEvent.ACTION_POINTER_UP: {
                int index = event.getActionIndex();
                int pointer = event.getPointerId(index);
                if (pointer <= MAX_POINTER) {
                    send(UP, pointer, event.getX(index), event.getY(index));
                }
                return true;
            }
            case MotionEvent.ACTION_UP: {
                if (isMouse(event)) {
                    mouseButtons(event, 0, now);
                    return true;
                }
                stopPress();
                send(UP, 0, event.getX(), event.getY());
                return true;
            }
            case MotionEvent.ACTION_CANCEL: {
                stopPress();
                send(CANCEL, 0, event.getX(), event.getY());
                return true;
            }
            default:
                return false;
        }
    }

    /** A key event; true when the game took it. */
    public boolean key(KeyEvent event) {
        int action = event.getAction();
        if (action == KeyEvent.ACTION_DOWN) {
            // The character a key produces reaches the game as text on
            // the way down; games read both the key and the character.
            int codepoint = event.getUnicodeChar();
            if (codepoint != 0) {
                Launcher.gameSendChar(codepoint);
            }
        }
        int engineAction = action == KeyEvent.ACTION_DOWN ? 0 : action == KeyEvent.ACTION_UP ? 1 : 2;
        Launcher.gameSendKey(event.getKeyCode(), event.getScanCode(), engineAction,
                event.getMetaState());
        return true;
    }

    /** A mouse or trackpad hover/scroll event; true when consumed. */
    public boolean hover(MotionEvent event) {
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_HOVER_MOVE:
                Launcher.gameSendHover(event.getX(), event.getY());
                return true;
            case MotionEvent.ACTION_SCROLL:
                Launcher.gameSendScroll(event.getAxisValue(MotionEvent.AXIS_HSCROLL),
                        event.getAxisValue(MotionEvent.AXIS_VSCROLL));
                return true;
            default:
                return false;
        }
    }

    private void startPress() {
        pressing = true;
        handler.removeCallbacks(tick);
        handler.postDelayed(tick, TICK_MS);
    }

    private void stopPress() {
        pressing = false;
        handler.removeCallbacks(tick);
    }

    private static boolean isMouse(MotionEvent event) {
        return event.getToolType(0) == MotionEvent.TOOL_TYPE_MOUSE;
    }

    /** A mouse click: the buttons that changed state since the last event. */
    private static void mouseButtons(MotionEvent event, int action, long now) {
        int state = event.getButtonState();
        if ((state & MotionEvent.BUTTON_PRIMARY) != 0) {
            Launcher.gameSendMouseButton(0, action);
        }
        if ((state & MotionEvent.BUTTON_SECONDARY) != 0) {
            Launcher.gameSendMouseButton(1, action);
        }
        if ((state & MotionEvent.BUTTON_TERTIARY) != 0) {
            Launcher.gameSendMouseButton(2, action);
        }
    }

    private static void send(int action, int pointer, float x, float y) {
        try {
            Launcher.gameSendMotion(action, pointer, x, y, SystemClock.uptimeMillis());
        } catch (Throwable ignored) {
            // An older engine library without the input natives: nothing
            // to feed; the game still runs.
        }
    }
}
