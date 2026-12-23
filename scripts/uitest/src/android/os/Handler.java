package android.os;

import java.util.ArrayList;
import java.util.List;

/**
 * Harness shim: the "main thread" message queue. Posts run inline; the
 * harness flushes delayed posts between render passes, so callbacks land
 * synchronously and renders see settled state.
 */
public class Handler {

    private static final List<Pending> queue = new ArrayList<Pending>();

    private static final class Pending {
        final long atMs;
        final Runnable runnable;

        Pending(long atMs, Runnable runnable) {
            this.atMs = atMs;
            this.runnable = runnable;
        }
    }

    private static final long NOW = Long.MIN_VALUE;

    public Handler() {
    }

    public Handler(Looper looper) {
    }

    public boolean post(Runnable runnable) {
        synchronized (queue) {
            queue.add(new Pending(NOW, runnable));
        }
        return true;
    }

    public boolean postDelayed(Runnable runnable, long delayMs) {
        synchronized (queue) {
            queue.add(new Pending(System.currentTimeMillis() + delayMs, runnable));
        }
        return true;
    }

    public void removeCallbacks(Runnable runnable) {
        synchronized (queue) {
            List<Pending> keep = new ArrayList<Pending>();
            for (Pending pending : queue) {
                if (pending.runnable != runnable) {
                    keep.add(pending);
                }
            }
            queue.clear();
            queue.addAll(keep);
        }
    }

    public static int queueDepth() {
        synchronized (queue) {
            return queue.size();
        }
    }

    /** Drain due posts (harness main loop) — now-posted first, then delayed. */
    public static void flush() {
        while (true) {
            Runnable runnable = nextDue();
            if (runnable == null) {
                return;
            }
            runnable.run();
        }
    }

    private static Runnable nextDue() {
        synchronized (queue) {
            long now = System.currentTimeMillis();
            Pending chosen = null;
            for (Pending pending : queue) {
                if (pending.atMs == NOW
                        || pending.atMs <= now) {
                    chosen = pending;
                    break;
                }
            }
            if (chosen == null) {
                return null;
            }
            queue.remove(chosen);
            return chosen.runnable;
        }
    }
}
