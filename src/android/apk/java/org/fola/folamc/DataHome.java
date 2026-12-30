package org.fola.folamc;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;

/**
 * The launcher's PUBLIC data home: {@code /storage/emulated/0/FolaMCData}.
 *
 * The data folder lives OUTSIDE Android/data (and outside the app-private
 * /data partition) on purpose: users must be able to drop mods, resource
 * packs, shader packs and worlds into their instances with ANY file
 * manager — something scoped storage under Android/data forbids. Every
 * launcher tree the core owns (Users/, JavaManager/, engine/, java/
 * instances/, assets/, catalog cache, settings.json, launcher.conf) is
 * rooted here, exactly one root the core pins via
 * {@code Launcher.init(baseDir)}.
 *
 * The folder was named {@code folamcdata} through 0.1.0_05; the rename to
 * {@code FolaMCData} migrates an old folder's content in on the next
 * start (see {@link #migrateInto(File, Context)}) — a case-insensitive
 * emulated volume resolves both names to the same folder, where the
 * migration is a natural no-op, and the old folder is never deleted.
 *
 * Access model (the one mobile launchers have proven):
 * - Android 11+ (API 30+): "All files access" —
 *   {@link Environment#isExternalStorageManager()} — granted through the
 *   system screen {@code ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION}.
 * - Android 10 (API 29): legacy storage + runtime WRITE permission.
 * - Android 9 and below (API ≤ 28): plain WRITE_EXTERNAL_STORAGE.
 *
 * The gate in MainActivity blocks the launcher init until the permission
 * resolves, so the data root is pinned exactly once per process with the
 * final location. When the permission is granted after an earlier
 * fallback start, the next launch migrates the fallback tree into the
 * public folder (the private tree is kept, never deleted).
 */
public final class DataHome {

    /** The public data folder name on the shared-storage root. */
    public static final String FOLDER = "FolaMCData";

    /** The pre-rename folder name (through 0.1.0_05) — its content
     * migrates into {@link #FOLDER} on the next start and the folder
     * itself is kept as a backup, never deleted. */
    public static final String LEGACY_FOLDER = "folamcdata";

    private DataHome() {
    }

    /** The public data root: /storage/emulated/0/FolaMCData. */
    public static File publicDir() {
        File external = Environment.getExternalStorageDirectory();
        return new File(external, FOLDER);
    }

    /** The pre-rename public root: /storage/emulated/0/folamcdata — the
     *  migration source, kept untouched after the copy. */
    private static File legacyPublicDir() {
        File external = Environment.getExternalStorageDirectory();
        return new File(external, LEGACY_FOLDER);
    }

    /**
     * True when the launcher may own the public folder: the OS granted
     * the access AND the folder actually writes (a probe file round-trips
     * — some devices report granted but fail on the emulated volume).
     */
    public static boolean hasPublicAccess() {
        if (!hasOsGrant()) {
            return false;
        }
        File dir = publicDir();
        if (!dir.exists() && !dir.mkdirs()) {
            return false;
        }
        File probe = new File(dir, ".folamc-probe");
        try {
            if (!probe.createNewFile() && !probe.isFile()) {
                return false;
            }
            probe.delete();
            return true;
        } catch (IOException noWrite) {
            return false;
        }
    }

    /** The OS-level grant alone (no write probe). */
    private static boolean hasOsGrant() {
        if (Build.VERSION.SDK_INT >= 30) {
            return Environment.isExternalStorageManager();
        }
        // API 23-29: the runtime WRITE grant (API ≤22 granted at install).
        return true;
    }

    /**
     * Fire the permission request for the current OS: the All-files-access
     * settings screen on 11+, the runtime WRITE dialog on 23-29 (23-29
     * uses the activity's requestPermissions callback; returning from the
     * settings screen on 30+ is observed in onResume instead).
     */
    public static void request(Activity activity, int requestCode) {
        if (Build.VERSION.SDK_INT >= 30) {
            try {
                Intent intent = new Intent(
                        android.provider.Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                        Uri.parse("package:" + activity.getPackageName()));
                activity.startActivityForResult(intent, requestCode);
            } catch (Throwable noSettingsScreen) {
                try {
                    activity.startActivity(new Intent(
                            android.provider.Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
                } catch (Throwable noScreenAtAll) {
                    // Some ROMs ship neither screen — the gate explains the
                    // manual path (Settings ▸ Apps ▸ FolaMC ▸ All files access).
                }
            }
            return;
        }
        if (Build.VERSION.SDK_INT >= 23) {
            activity.requestPermissions(
                    new String[]{android.Manifest.permission.WRITE_EXTERNAL_STORAGE},
                    requestCode);
        }
    }

    /**
     * The fallback root when the user declines: the app's own external
     * files dir (still user-visible through file managers on Android 9
     * and below, restricted on 10+). A notice always tells the user the
     * launcher prefers the public folder.
     */
    public static File fallbackDir(Context context) {
        File external = context.getExternalFilesDir(null);
        if (external == null) {
            external = context.getFilesDir();
        }
        return external;
    }

    /**
     * One-time migrations into {@code target}, best effort, never
     * deleting the source:
     * - the old public folder (/storage/emulated/0/folamcdata — the
     *   pre-rename name) moves in first when the new folder only holds
     *   launcher defaults (a case-insensitive volume resolves both names
     *   to the same folder, where the content checks alone skip the
     *   copy);
     * - the old app-private tree (/data/data/&lt;pkg&gt;/files — builds
     *   before the public home) moves in next;
     * - then a previous fallback tree (Android/data/.../files) moves in
     *   last.
     * A target that already has real launcher content wins; sources stay
     * untouched as a backup.
     */
    public static void migrateInto(File target, Context context) {
        try {
            File oldPublic = legacyPublicDir();
            if (hasLauncherContent(oldPublic) && !hasLauncherContent(target)) {
                copyTree(oldPublic, target);
            }
            File legacyPrivate = new File(context.getFilesDir(), "");
            if (hasLauncherContent(legacyPrivate) && !hasLauncherContent(target)) {
                copyTree(legacyPrivate, target);
            }
            File fallback = context.getExternalFilesDir(null);
            if (fallback != null && hasLauncherContent(fallback)
                    && !hasLauncherContent(target)) {
                copyTree(fallback, target);
            }
        } catch (Throwable bestEffort) {
            // Migration is opportunistic: a failed copy leaves the source
            // intact and the launcher starts on a fresh tree.
        }
    }

    /**
     * True when a folder holds launcher state worth migrating: a
     * settings.json, a Users tree, managed runtimes or instances. A
     * freshly-created empty root is not content.
     */
    private static boolean hasLauncherContent(File dir) {
        if (dir == null || !dir.isDirectory()) {
            return false;
        }
        if (new File(dir, "settings.json").isFile()
                || new File(dir, "launcher.conf").isFile()
                || new File(dir, "Users").isDirectory()
                || new File(dir, "engine").isDirectory()
                || new File(dir, "java").isDirectory()
                || new File(dir, "launcher").isDirectory()
                || new File(dir, "JavaManager").isDirectory()) {
            return true;
        }
        File[] entries = dir.listFiles();
        return entries != null && entries.length > 0;
    }

    /** Recursive copy (dirs and files); never overwrites existing entries. */
    private static void copyTree(File from, File to) throws IOException {
        File[] entries = from.listFiles();
        if (entries == null) {
            return;
        }
        if (!to.exists() && !to.mkdirs()) {
            throw new IOException("could not create " + to);
        }
        for (File entry : entries) {
            File dest = new File(to, entry.getName());
            if (entry.isDirectory()) {
                copyTree(entry, dest);
            } else if (entry.isFile() && !dest.exists()) {
                copyFile(entry, dest);
            }
        }
    }

    private static void copyFile(File from, File to) throws IOException {
        FileInputStream in = null;
        FileOutputStream out = null;
        try {
            in = new FileInputStream(from);
            out = new FileOutputStream(to);
            byte[] buffer = new byte[16384];
            int read;
            while ((read = in.read(buffer)) > 0) {
                out.write(buffer, 0, read);
            }
        } finally {
            if (in != null) {
                try {
                    in.close();
                } catch (IOException ignored) {
                    // the copy already finished or failed cleanly
                }
            }
            if (out != null) {
                try {
                    out.close();
                } catch (IOException ignored) {
                    // same
                }
            }
        }
    }
}
