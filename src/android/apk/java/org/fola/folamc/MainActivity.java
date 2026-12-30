package org.fola.folamc;

import android.app.Activity;
import android.content.res.Configuration;
import android.graphics.Color;
import android.os.Bundle;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import org.fola.folamc.ui.DeviceProfile;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.LoginView;
import org.fola.folamc.ui.MainView;
import org.fola.folamc.ui.ModeSelectView;
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.SafeInsets;
import org.fola.folamc.ui.SplashView;
import org.fola.folamc.ui.StorageGateView;

import org.json.JSONObject;

/**
 * The FolaMC Android launcher — the RootView equivalent of the desktop
 * app. One activity hosts the whole screen machine (Splash -> Login ->
 * ModeSelect -> Main, with the fullscreen Settings and the dialogs layered
 * on top), and the Android back button replays the desktop Escape routes.
 *
 * Screen changes run the M3 shared-axis X transition (the desktop's
 * morphing hand-off): the outgoing screen slides/fades out while the
 * incoming one slides/fades in with the expressive spring curve.
 *
 * The launcher logic itself is not here: every piece of state (settings,
 * accounts, instances, catalog) is served from the shared launcher-core
 * crate through the Launcher JNI bridge, on worker threads.
 */
public final class MainActivity extends Activity {

    private FrameLayout root;
    private DeviceProfile profile;
    private View currentScreen;

    private SplashView splash;
    private LoginView login;
    private ModeSelectView modeSelect;
    private MainView main;

    /** The storage-permission gate (null once resolved). */
    private StorageGateView storageGate;
    /** A notice kept until MainView exists (the fallback-data notice). */
    private String pendingNotice;
    private static final int REQUEST_STORAGE = 44;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        FolaApp app = FolaApp.get();

        profile = DeviceProfile.of(getResources());

        root = new FrameLayout(this);
        root.setBackgroundColor(app.theme().background);
        root.setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        setContentView(root);
        // The one insets listener: every layer pads through SafeInsets.
        SafeInsets.install(root);

        // The desktop starts on Login under the splash; the splash then
        // falls away. Do the same: build Login first, cover it.
        showLogin();
        splash = new SplashView(this, new SplashView.Listener() {
            @Override
            public void onSplashFinished() {
                splash = null;
            }
        });
        root.addView(splash, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        // The data folder is the PUBLIC /storage/emulated/0/FolaMCData —
        // users must be able to drop mods, packs and worlds in with any
        // file manager, which Android/data forbids. Launcher.init pins
        // exactly one root per process, so the pin only happens once the
        // access resolved: granted → public now, declined → the fallback
        // root with a notice.
        if (DataHome.hasPublicAccess()) {
            initLauncher(DataHome.publicDir());
        } else {
            showStorageGate();
        }
    }

    /**
     * Pin the launcher data root and queue the first loads. Runs on the
     * worker pool; the migration moves any earlier private/fallback tree
     * into the public home first (best effort, sources kept as backup).
     */
    private void initLauncher(final java.io.File dataDir) {
        final FolaApp app = FolaApp.get();
        app.worker(new Runnable() {
            @Override
            public void run() {
                if (dataDir != null) {
                    DataHome.migrateInto(dataDir, MainActivity.this);
                }
                try {
                    Launcher.init(dataDir == null
                            ? DataHome.fallbackDir(MainActivity.this).getAbsolutePath()
                            : dataDir.getAbsolutePath());
                } catch (Throwable ignored) {
                    // Engine/Launcher natives missing: the UI shows a
                    // "library not loaded" card instead of crashing.
                }
                // Queue the loads only after init has pinned the data dir —
                // settings/accounts read the wrong home otherwise. These
                // still run on the shared worker pool (never the UI thread)
                // and deliver their results through FolaApp's callbacks.
                app.loadSettings(null);
                app.loadAccounts(new FolaApp.Ui<Boolean>() {
                    @Override
                    public void onUi(Boolean ok) {
                        // Once accounts + settings have landed, the
                        // returning-Microsoft user jumps straight into the
                        // launcher (the desktop's RootView does the same).
                        maybeSkipLoginForMicrosoft();
                    }
                });
                app.loadVersionInfo();
            }
        });
    }

    // ----------------------------------------------------------------
    // Storage gate

    /**
     * The storage gate over the splash: the public FolaMCData card
     * (StorageGateView) until the permission resolves.
     */
    private void showStorageGate() {
        StorageGateView gate = new StorageGateView(this, REQUEST_STORAGE,
                new StorageGateView.Resolved() {
                    @Override
                    public void onGateResolved(java.io.File dir, String notice) {
                        resolveStorageGate(dir, notice);
                    }
                });
        root.addView(gate, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        storageGate = gate;
    }

    /** The gate resolved: pin {@code dir} and lift the card away. */
    private void resolveStorageGate(java.io.File dir, String notice) {
        if (storageGate == null) {
            return;
        }
        View gate = storageGate;
        storageGate = null;
        pendingNotice = notice;
        if (gate.getParent() == root) {
            root.removeView(gate);
        }
        if (splash != null) {
            // The splash timer was covered by the gate; give it its full
            // run now (the desktop's reveal stays continuous).
            splash.resetHold();
        }
        initLauncher(dir);
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (storageGate != null && DataHome.hasPublicAccess()) {
            // Back from the All-files-access screen with the grant.
            resolveStorageGate(DataHome.publicDir(), null);
        }
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions,
                                           int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == REQUEST_STORAGE && storageGate != null
                && DataHome.hasPublicAccess()) {
            resolveStorageGate(DataHome.publicDir(), null);
        }
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        profile = DeviceProfile.of(getResources());
        // The bars move with the window (rotation, fold, multi-window):
        // ask for a fresh dispatch so every padded layer re-pads.
        if (root != null) {
            root.requestApplyInsets();
        }
        if (login != null) {
            login.applyProfile(profile);
        }
        if (storageGate != null) {
            storageGate.applyProfile(profile);
        }
        if (modeSelect != null) {
            modeSelect.applyProfile(profile);
        }
        if (main != null) {
            main.applyProfile(profile);
        }
    }

    @Override
    public void onBackPressed() {
        if (splash != null || storageGate != null) {
            return;
        }
        if (main != null && main.onBack()) {
            return;
        }
        if (modeSelect != null) {
            // From mode select the desktop goes back to Login.
            showLogin();
            return;
        }
        super.onBackPressed();
    }

    // ----------------------------------------------------------------
    // Screens

    private void clearScreens() {
        root.removeAllViews();
        login = null;
        modeSelect = null;
        main = null;
        currentScreen = null;
    }

    /**
     * Mount `next` over `previous` with the shared-axis hand-off. On the
     * harness (Motion.seen) the swap is instant so renders are stable.
     */
    private void transition(View previous, View next, boolean forward) {
        if (next == null) {
            return;
        }
        root.addView(next, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        currentScreen = next;
        if (previous != null && previous != next && previous.getParent() == root) {
            if (Motion.seen) {
                root.removeView(previous);
            } else {
                Motion.screenOut(previous, forward);
                previous.postDelayed(new Runnable() {
                    @Override
                    public void run() {
                        if (previous.getParent() == root) {
                            root.removeView(previous);
                        }
                    }
                }, Motion.T_SPATIAL_FAST + 40);
            }
        }
        Motion.screenIn(next, forward);
    }

    /** Enter the Login screen (also the Logout destination). */
    public void showLogin() {
        View previous = currentScreen;
        clearScreens();
        root.setBackgroundColor(FolaApp.get().theme().background);
        login = new LoginView(this, new LoginView.Listener() {
            @Override
            public void onSignInFinished() {
                showModeSelect();
            }

            @Override
            public void onNotNow() {
                showModeSelect();
            }
        });
        transition(previous, login, false);
    }

    /**
     * The returning-Microsoft jump (mirrors the desktop's RootView::new):
     * a signed-in Microsoft account skips the login screen entirely —
     * straight into the launcher (Main when the Java engine was chosen
     * before, the engine select otherwise). Runs once after accounts +
     * settings have loaded; the silent account refresh rides along so the
     * user walks in on a live session instead of a stale one.
     */
    private void maybeSkipLoginForMicrosoft() {
        if (login == null || storageGate != null) {
            // Already past the login screen (or still gated) — nothing to
            // skip; the normal navigation owns the flow from here.
            return;
        }
        JSONObject accounts = FolaApp.get().accounts();
        if (accounts == null || !accounts.optBoolean("microsoft", false)) {
            return; // no signed-in Microsoft account — the login screen stands
        }
        String engine = "";
        JSONObject settings = FolaApp.get().settings();
        if (settings != null) {
            engine = settings.optString("engine", "");
        }
        // Refresh the account on the way in (fire-and-forget, errors only
        // log — the session still works until its token dies).
        FolaApp.get().call(new FolaApp.LauncherCall<String>() {
            @Override
            public String run() throws Exception {
                return Launcher.sessionRefresh();
            }
        }, null);
        if ("java".equals(engine)) {
            showMain();
        } else {
            showModeSelect();
        }
    }

    /** Enter the engine mode select (Java vs Rust cards). */
    public void showModeSelect() {
        View previous = currentScreen;
        clearScreens();
        root.setBackgroundColor(Color.parseColor("#09090C"));
        modeSelect = new ModeSelectView(this, profile, new ModeSelectView.Listener() {
            @Override
            public void onEngineChosen() {
                showMain();
            }
        });
        transition(previous, modeSelect, true);
    }

    /** Enter the launcher shell (topbar + adaptive nav + tabs). */
    public void showMain() {
        View previous = currentScreen;
        clearScreens();
        root.setBackgroundColor(FolaApp.get().theme().background);
        main = new MainView(this, profile);
        transition(previous, main, true);
        if (main != null) {
            main.setSelected(0, false);
            if (pendingNotice != null) {
                final String notice = pendingNotice;
                pendingNotice = null;
                main.post(new Runnable() {
                    @Override
                    public void run() {
                        main.showNotice(notice);
                    }
                });
            }
        }
    }

    public DeviceProfile profile() {
        return profile;
    }

    // ----------------------------------------------------------------
    // Add-more import (§8): the document picker hands the picked content
    // to the bridge, which copies it into the instance's category folders
    // (never overwriting). Files come through ACTION_OPEN_DOCUMENT; a
    // world comes through ACTION_OPEN_DOCUMENT_TREE (the whole folder).

    private static final int REQUEST_PICK_FILES = 41;
    private static final int REQUEST_PICK_TREE = 42;
    private static final int REQUEST_SAVE_EXPORT = 43;
    private static final int REQUEST_PICK_MODPACK = 45;
    private static final int REQUEST_PICK_LAUNCHER = 46;
    private static final int REQUEST_PICK_JAVA = 47;
    private int pickJavaMajor;

    private String importRel;
    private String importCategory;
    private String exportStagedPath;

    /**
     * The modpack archive picker (the create dialog's "Upload a
     * modpack"): ACTION_OPEN_DOCUMENT for .mrpack/.zip/.fmcpack/.fmczip
     * — the picked file is staged into the cache, then MainView runs the
     * inspect + destination + install flow.
     */
    public void pickModpackArchive() {
        try {
            android.content.Intent intent = new android.content.Intent(
                    android.content.Intent.ACTION_OPEN_DOCUMENT);
            intent.addCategory(android.content.Intent.CATEGORY_OPENABLE);
            intent.setType("*/*");
            String[] mimes = {
                    "application/zip", "application/x-zip-compressed",
                    "application/octet-stream",
            };
            intent.putExtra(android.content.Intent.EXTRA_MIME_TYPES, mimes);
            startActivityForResult(intent, REQUEST_PICK_MODPACK);
        } catch (Throwable noPicker) {
            if (main != null) {
                main.showNotice("No document picker on this device.");
            }
        }
    }

    /**
     * The Java executable picker (Settings > Java installation, the
     * Browse button): ACTION_OPEN_DOCUMENT — the picked file's real
     * path (external-storage documents resolve to /storage/emulated/0/…)
     * lands in the executable field that asked for it.
     */
    public void pickJavaExecutable(int major) {
        pickJavaMajor = major;
        try {
            android.content.Intent intent = new android.content.Intent(
                    android.content.Intent.ACTION_OPEN_DOCUMENT);
            intent.addCategory(android.content.Intent.CATEGORY_OPENABLE);
            intent.setType("*/*");
            startActivityForResult(intent, REQUEST_PICK_JAVA);
        } catch (Throwable noPicker) {
            if (main != null) {
                main.showNotice("No document picker on this device.");
            }
        }
    }

    /**
     * Resolve a picked document Uri to a real filesystem path when the
     * provider is the external storage (the launcher's public tree);
     * null when the document lives somewhere the bridge cannot reach.
     */
    private String resolveRealPath(android.net.Uri uri) {
        if (uri == null) {
            return null;
        }
        if ("file".equals(uri.getScheme())) {
            return uri.getPath();
        }
        try {
            android.database.Cursor cursor = getContentResolver().query(uri,
                    new String[]{android.provider.DocumentsContract.Document.COLUMN_DOCUMENT_ID},
                    null, null, null);
            if (cursor != null) {
                try {
                    if (cursor.moveToFirst()) {
                        String id = cursor.getString(0);
                        if (id != null && id.startsWith("primary:")) {
                            return "/storage/emulated/0/"
                                    + id.substring("primary:".length());
                        }
                    }
                } finally {
                    cursor.close();
                }
            }
        } catch (Throwable ignored) {
            // not an external-storage document
        }
        return null;
    }

    /** The Java executable pick answered: route the path into Settings. */
    private void handleJavaPick(int resultCode, android.content.Intent data) {
        int major = pickJavaMajor;
        pickJavaMajor = 0;
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            return;
        }
        String path = resolveRealPath(data.getData());
        if (main == null) {
            return;
        }
        if (path == null || path.isEmpty()) {
            main.showNotice("That file is not in shared storage \u2014 "
                    + "type its path instead.");
            return;
        }
        main.onJavaExecutablePicked(major, path);
    }

    /**
     * The other-launcher folder picker (the create dialog's "Import
     * instance"): ACTION_OPEN_DOCUMENT_TREE — the picked launcher folder
     * (Prism/CurseForge/…) is staged, then the bridge's
     * import_launcher_paths scans it.
     */
    public void pickLauncherImportFolder() {
        try {
            android.content.Intent intent = new android.content.Intent(
                    android.content.Intent.ACTION_OPEN_DOCUMENT_TREE);
            startActivityForResult(intent, REQUEST_PICK_LAUNCHER);
        } catch (Throwable noPicker) {
            if (main != null) {
                main.showNotice("No document picker on this device.");
            }
        }
    }

    /**
     * Open the system save picker for a staged export archive (the
     * "Export instance" flow): the packed file already sits in the app
     * cache; the picked destination receives a streamed copy.
     */
    public void pickExportDestination(String stagedPath, String fileName, String mime) {
        exportStagedPath = stagedPath;
        try {
            android.content.Intent intent = new android.content.Intent(
                    android.content.Intent.ACTION_CREATE_DOCUMENT);
            intent.addCategory(android.content.Intent.CATEGORY_OPENABLE);
            intent.setType(mime == null || mime.isEmpty() ? "application/zip" : mime);
            intent.putExtra(android.content.Intent.EXTRA_TITLE,
                    fileName == null ? "folamc-export.zip" : fileName);
            startActivityForResult(intent, REQUEST_SAVE_EXPORT);
        } catch (Throwable noPicker) {
            if (main != null) {
                main.showNotice("No document picker on this device \u2014 the export is in "
                        + stagedPath + ".");
            }
        }
    }

    /** Open the picker for one instance's Add-more import. */
    public void pickInstanceImport(String rel, String category, boolean folder) {
        importRel = rel;
        importCategory = category;
        try {
            android.content.Intent intent = new android.content.Intent(
                    folder
                            ? android.content.Intent.ACTION_OPEN_DOCUMENT_TREE
                            : android.content.Intent.ACTION_OPEN_DOCUMENT);
            if (!folder) {
                intent.addCategory(android.content.Intent.CATEGORY_OPENABLE);
                intent.setType("*/*");
                intent.putExtra(android.content.Intent.EXTRA_ALLOW_MULTIPLE, true);
            }
            startActivityForResult(intent,
                    folder ? REQUEST_PICK_TREE : REQUEST_PICK_FILES);
        } catch (Throwable noPicker) {
            if (main != null) {
                main.showNotice("No document picker on this device.");
            }
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode,
                                    android.content.Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQUEST_SAVE_EXPORT) {
            handleExportResult(resultCode, data);
            return;
        }
        if (requestCode == REQUEST_PICK_MODPACK) {
            handleModpackPick(resultCode, data);
            return;
        }
        if (requestCode == REQUEST_PICK_LAUNCHER) {
            handleLauncherImportPick(resultCode, data);
            return;
        }
        if (requestCode == REQUEST_PICK_JAVA) {
            handleJavaPick(resultCode, data);
            return;
        }
        final String rel = importRel;
        final String category = importCategory;
        importRel = null;
        importCategory = null;
        if ((requestCode != REQUEST_PICK_FILES && requestCode != REQUEST_PICK_TREE)
                || resultCode != RESULT_OK || data == null || rel == null) {
            return;
        }
        final java.util.ArrayList<android.net.Uri> uris =
                new java.util.ArrayList<android.net.Uri>();
        if (requestCode == REQUEST_PICK_TREE && data.getData() != null) {
            uris.add(data.getData());
        } else if (data.getClipData() != null) {
            android.content.ClipData clip = data.getClipData();
            for (int i = 0; i < clip.getItemCount(); i++) {
                android.net.Uri uri = clip.getItemAt(i).getUri();
                if (uri != null) {
                    uris.add(uri);
                }
            }
        } else if (data.getData() != null) {
            uris.add(data.getData());
        }
        if (uris.isEmpty()) {
            return;
        }
        FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                try {
                    java.util.ArrayList<String> paths =
                            new java.util.ArrayList<String>();
                    java.io.File staged = new java.io.File(getCacheDir(), "imported");
                    staged.mkdirs();
                    for (int i = 0; i < uris.size(); i++) {
                        java.io.File copy = stage(staged, uris.get(i), i,
                                requestCode == REQUEST_PICK_TREE);
                        if (copy != null) {
                            paths.add(copy.getAbsolutePath());
                        }
                    }
                    if (paths.isEmpty()) {
                        if (main != null) {
                            main.showNotice("Nothing could be read from the picker.");
                        }
                        return;
                    }
                    org.json.JSONArray arr = new org.json.JSONArray();
                    for (String path : paths) {
                        arr.put(path);
                    }
                    String raw = Launcher.instanceImportContent(rel, category,
                            arr.toString());
                    org.json.JSONObject parsed = new org.json.JSONObject(raw);
                    final String notice = parsed.optBoolean("ok")
                            ? "Imported " + parsed.optInt("imported", 0) + " item"
                            + (parsed.optInt("imported", 0) == 1 ? "" : "s") + "."
                            : parsed.optString("error", "The import failed.");
                    if (main != null) {
                        main.showNotice(notice);
                        main.refreshInstances();
                    }
                } catch (Throwable t) {
                    if (main != null) {
                        main.showNotice("The import failed: " + t.getMessage());
                    }
                }
            }
        });
    }

    /**
     * The modpack archive pick answered: stage the file into the cache
     * (SAF gives a content Uri, the bridge reads a path), then hand it
     * to MainView's inspect → destination → install flow.
     */
    private void handleModpackPick(int resultCode, android.content.Intent data) {
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            return;
        }
        final android.net.Uri uri = data.getData();
        FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                try {
                    java.io.File staged = new java.io.File(getCacheDir(), "modpacks");
                    staged.mkdirs();
                    java.io.File out = new java.io.File(staged,
                            uniqueName(staged, displayName(uri) == null
                                    ? "pack.zip" : displayName(uri)));
                    java.io.InputStream in = null;
                    java.io.OutputStream outStream = null;
                    try {
                        in = getContentResolver().openInputStream(uri);
                        outStream = new java.io.FileOutputStream(out);
                        byte[] buffer = new byte[16384];
                        int read;
                        while ((read = in.read(buffer)) > 0) {
                            outStream.write(buffer, 0, read);
                        }
                    } finally {
                        if (in != null) {
                            try {
                                in.close();
                            } catch (Exception ignored) {
                                // copy finished or failed cleanly
                            }
                        }
                        if (outStream != null) {
                            try {
                                outStream.close();
                            } catch (Exception ignored) {
                                // same
                            }
                        }
                    }
                    if (main != null) {
                        main.importModpack(out.getAbsolutePath());
                    }
                } catch (Throwable t) {
                    if (main != null) {
                        main.showNotice("Could not read the picked modpack: "
                                + t.getMessage());
                    }
                }
            }
        });
    }

    /**
     * The launcher-folder pick answered: stage the tree into the cache
     * (the whole launcher folder), then the bridge's
     * import_launcher_paths scans it for instances.
     */
    private void handleLauncherImportPick(int resultCode, android.content.Intent data) {
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            return;
        }
        final android.net.Uri treeUri = data.getData();
        FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                try {
                    java.io.File staged = new java.io.File(getCacheDir(), "launcher-import");
                    staged.mkdirs();
                    java.io.File dir = new java.io.File(staged,
                            uniqueName(staged, displayName(treeUri) == null
                                    ? "launcher" : displayName(treeUri)));
                    dir.mkdirs();
                    copyTree(treeUri, dir, 0);
                    if (main != null) {
                        main.importLauncherFolder(dir.getAbsolutePath());
                    }
                } catch (Throwable t) {
                    if (main != null) {
                        main.showNotice("Could not read the picked folder: "
                                + t.getMessage());
                    }
                }
            }
        });
    }

    /**
     * The export save picker answered: stream the staged archive into
     * the picked destination (worker thread), then clean the stage.
     */
    private void handleExportResult(int resultCode, android.content.Intent data) {
        final String staged = exportStagedPath;
        exportStagedPath = null;
        if (resultCode != RESULT_OK || data == null || data.getData() == null
                || staged == null) {
            if (main != null && staged != null) {
                main.showNotice("The export was cancelled \u2014 the file is at " + staged + ".");
            }
            return;
        }
        final android.net.Uri dest = data.getData();
        FolaApp.get().worker(new Runnable() {
            @Override
            public void run() {
                java.io.InputStream in = null;
                java.io.OutputStream out = null;
                try {
                    in = new java.io.FileInputStream(staged);
                    out = getContentResolver().openOutputStream(dest, "w");
                    if (out == null) {
                        throw new IllegalStateException("the destination is not writable");
                    }
                    byte[] buffer = new byte[16384];
                    int read;
                    while ((read = in.read(buffer)) > 0) {
                        out.write(buffer, 0, read);
                    }
                    new java.io.File(staged).delete();
                    if (main != null) {
                        main.showNotice("The export is saved.");
                    }
                } catch (Throwable t) {
                    if (main != null) {
                        main.showNotice("Could not save the export: " + t.getMessage());
                    }
                } finally {
                    if (in != null) {
                        try {
                            in.close();
                        } catch (Exception ignored) {
                        }
                    }
                    if (out != null) {
                        try {
                            out.close();
                        } catch (Exception ignored) {
                        }
                    }
                }
            }
        });
    }

    /**
     * Copy one picked Uri into the cache. Files stream straight in; a
     * document tree copies its documents recursively (the world's files).
     * Names come from the provider when it exposes them (OpenableColumns),
     * falling back to pick-N.
     */
    private java.io.File stage(java.io.File staged, android.net.Uri uri,
                               int index, boolean tree) throws Exception {
        String name = displayName(uri);
        java.io.File out = new java.io.File(staged, uniqueName(staged,
                name == null || name.isEmpty()
                        ? "pick-" + index : name));
        if (tree) {
            java.io.File dir = new java.io.File(staged, uniqueName(staged,
                    name == null || name.isEmpty() ? "world-" + index : name));
            copyTree(uri, dir, 0);
            return dir;
        }
        java.io.InputStream in = null;
        java.io.OutputStream outStream = null;
        try {
            in = getContentResolver().openInputStream(uri);
            if (in == null) {
                return null;
            }
            outStream = new java.io.FileOutputStream(out);
            byte[] buffer = new byte[16384];
            int read;
            while ((read = in.read(buffer)) > 0) {
                outStream.write(buffer, 0, read);
            }
            return out;
        } finally {
            if (in != null) {
                try {
                    in.close();
                } catch (Exception ignored) {
                    // the copy already finished or failed cleanly
                }
            }
            if (outStream != null) {
                try {
                    outStream.close();
                } catch (Exception ignored) {
                    // same
                }
            }
        }
    }

    /** Never overwrite a staged name: "name (2)", "name (3)"…. */
    private static String uniqueName(java.io.File dir, String name) {
        java.io.File candidate = new java.io.File(dir, name);
        if (!candidate.exists()) {
            return name;
        }
        String stem = name;
        String ext = "";
        int dot = name.lastIndexOf('.');
        if (dot > 0) {
            stem = name.substring(0, dot);
            ext = name.substring(dot);
        }
        for (int n = 2; ; n++) {
            String numbered = stem + " (" + n + ")" + ext;
            if (!new java.io.File(dir, numbered).exists()) {
                return numbered;
            }
        }
    }

    /** The provider's display name (OpenableColumns), null when absent. */
    private String displayName(android.net.Uri uri) {
        try {
            android.database.Cursor cursor = getContentResolver().query(
                    uri, null, null, null, null);
            if (cursor == null) {
                return null;
            }
            try {
                int index = cursor.getColumnIndex(
                        android.provider.OpenableColumns.DISPLAY_NAME);
                if (index >= 0 && cursor.moveToFirst()) {
                    return cursor.getString(index);
                }
            } finally {
                cursor.close();
            }
        } catch (Throwable ignored) {
            // the provider does not expose a name — the fallback kicks in
        }
        return null;
    }

    /**
     * Copy a picked document tree into {@code dir} (the world folder).
     * Providers without tree support copy nothing and the import reports
     * it — the desktop path still covers folder imports.
     */
    private void copyTree(android.net.Uri treeUri, java.io.File dir, int depth)
            throws Exception {
        if (depth > 8) {
            return;
        }
        android.net.Uri children = android.provider.DocumentsContract
                .buildChildDocumentsUriUsingTree(treeUri,
                        android.provider.DocumentsContract.getTreeDocumentId(treeUri));
        android.database.Cursor cursor = getContentResolver().query(
                children, null, null, null, null);
        if (cursor == null) {
            return;
        }
        try {
            while (cursor.moveToNext()) {
                String docId = cursor.getString(cursor.getColumnIndex(
                        android.provider.DocumentsContract.Document.COLUMN_DOCUMENT_ID));
                String name = cursor.getString(cursor.getColumnIndex(
                        android.provider.DocumentsContract.Document.COLUMN_DISPLAY_NAME));
                String mime = cursor.getString(cursor.getColumnIndex(
                        android.provider.DocumentsContract.Document.COLUMN_MIME_TYPE));
                if (docId == null) {
                    continue;
                }
                android.net.Uri docUri = android.provider.DocumentsContract
                        .buildDocumentUriUsingTree(treeUri, docId);
                if (android.provider.DocumentsContract.Document.MIME_TYPE_DIR
                        .equals(mime)) {
                    java.io.File sub = new java.io.File(dir,
                            name == null ? "folder" : name);
                    sub.mkdirs();
                    copyTree(docUri, sub, depth + 1);
                } else {
                    java.io.File file = new java.io.File(dir,
                            name == null ? "file" : name);
                    java.io.InputStream in = null;
                    java.io.OutputStream out = null;
                    try {
                        in = getContentResolver().openInputStream(docUri);
                        if (in == null) {
                            continue;
                        }
                        out = new java.io.FileOutputStream(file);
                        byte[] buffer = new byte[16384];
                        int read;
                        while ((read = in.read(buffer)) > 0) {
                            out.write(buffer, 0, read);
                        }
                    } finally {
                        if (in != null) {
                            try {
                                in.close();
                            } catch (Exception ignored) {
                                // copy finished or failed cleanly
                            }
                        }
                        if (out != null) {
                            try {
                                out.close();
                            } catch (Exception ignored) {
                                // same
                            }
                        }
                    }
                }
            }
        } finally {
            cursor.close();
        }
    }

    @Override
    protected void onDestroy() {
        // Discord Rich Presence parity: the desktop's exit path clears the
        // activity and stops the worker (root.rs shutdown). Only a real
        // finish (back press) — a config-change recreate keeps it alive.
        if (isFinishing()) {
            try {
                Launcher.discordShutdown();
            } catch (Throwable ignored) {
                // older .so without the shim — nothing to stop
            }
        }
        super.onDestroy();
    }
}
