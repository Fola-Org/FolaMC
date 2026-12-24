import android.app.Activity;
import android.app.Dialog;
import android.content.res.Configuration;
import android.content.res.Resources;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.Handler;
import android.util.DisplayMetrics;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import org.fola.folamc.Launcher;
import org.fola.folamc.R;
import org.fola.folamc.ui.DeviceProfile;
import org.fola.folamc.ui.FolaApp;
import org.fola.folamc.ui.FolaTheme;
import org.fola.folamc.ui.LoginView;
import org.fola.folamc.ui.MainView;
import org.fola.folamc.ui.ModeSelectView;
import org.fola.folamc.ui.Motion;
import org.fola.folamc.ui.SplashView;
import org.fola.folamc.ui.dialogs.AddAccountDialog;
import org.fola.folamc.ui.dialogs.CreateInstanceDialog;
import org.fola.folamc.ui.dialogs.DestinationDialog;
import org.fola.folamc.ui.dialogs.JavaPickerDialog;
import org.fola.folamc.ui.dialogs.PreparingDialog;
import org.fola.folamc.ui.dialogs.IconEditorDialog;
import org.fola.folamc.ui.dialogs.VersionPickerDialog;
import org.fola.folamc.ui.settings.SettingsLayer;

import java.io.File;
import java.lang.reflect.Field;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * The UI test harness: mounts every launcher screen at several device
 * sizes, lays the view tree out with the shim's layout engine, and draws
 * PNGs under Build/uitest/<size>/ so the full surface can be inspected.
 */
public final class Render {

    private static final class Size {
        final String label;
        final int widthDp;
        final int heightDp;
        final float density;

        Size(String label, int widthDp, int heightDp, float density) {
            this.label = label;
            this.widthDp = widthDp;
            this.heightDp = heightDp;
            this.density = density;
        }
    }

    // Every size renders at the launcher's target DPI: HDPI 240
    // (density 1.5) — Ui.dp pins the same scale on the device.
    private static final Size[] SIZES = {
            new Size("phone-360x800", 360, 800, 1.5f),
            new Size("tablet-800x1200", 800, 1200, 1.5f),
            new Size("tablet-landscape-1000x640", 1000, 640, 1.5f),
    };

    private Resources resources;
    private Map<Integer, String> drawableNames = new HashMap<Integer, String>();
    private Map<Integer, String> rawNames = new HashMap<Integer, String>();
    private int pngIndex;

    private final Activity activity = new Activity() {
    };

    public static void main(String[] args) throws Exception {
        Motion.seen = true;
        Render render = new Render();
        render.run();
    }

    private void run() throws Exception {
        File resDir = new File(projectRoot(), "src/android/apk/res");
        // The id→name maps come straight from the generated R classes, so
        // the harness renders exactly the ids the app compiles against —
        // a second id scheme here would silently blank every image.
        try {
            for (java.lang.reflect.Field f
                    : org.fola.folamc.R.drawable.class.getFields()) {
                drawableNames.put(f.getInt(null), f.getName());
            }
            for (java.lang.reflect.Field f
                    : org.fola.folamc.R.raw.class.getFields()) {
                rawNames.put(f.getInt(null), f.getName());
            }
        } catch (IllegalAccessException e) {
            throw new IllegalStateException(e);
        }

        resources = new Resources();
        resources.mount(resDir, drawableNames, rawNames,
                mipmapPaths());
        activity.setResources(resources);

        // Seed FolaApp with the fixture settings/accounts (the fixtures in
        // Launcher.java answer the same shapes the device .so answers).
        seedFolaApp();

        File outDir = new File(projectRoot(), "Build/uitest");
        outDir.mkdirs();

        for (Size size : SIZES) {
            DisplayMetrics metrics = resources.getDisplayMetrics();
            metrics.density = size.density;
            metrics.scaledDensity = size.density;
            metrics.widthPixels = Math.round(size.widthDp * size.density);
            metrics.heightPixels = Math.round(size.heightDp * size.density);

            Configuration configuration = resources.getConfiguration();
            configuration.screenWidthDp = size.widthDp;
            configuration.screenHeightDp = size.heightDp;
            configuration.smallestScreenWidthDp =
                    Math.min(size.widthDp, size.heightDp);

            File dir = new File(outDir, size.label);
            dir.mkdirs();
            renderAll(dir, size);
        }
        System.out.println("Rendered " + pngIndex + " pages into Build/uitest");
    }


    private Map<Integer, String> mipmapPaths() {
        Map<Integer, String> map = new HashMap<Integer, String>();
        File mipmap = new File(projectRoot(),
                "src/lib/assets/96/Try2hardx/launcher.png");
        if (!mipmap.exists()) {
            mipmap = new File(projectRoot(),
                    "src/lib/assets/512/Try2hardx/launcher.png");
        }
        map.put(org.fola.folamc.R.mipmap.launcher, mipmap.getAbsolutePath());
        return map;
    }

    private static File projectRoot() {
        return new File(System.getProperty("user.dir"));
    }

    private void seedFolaApp() throws Exception {
        FolaApp app = FolaApp.get();
        Field settings = FolaApp.class.getDeclaredField("settings");
        settings.setAccessible(true);
        settings.set(app, new org.json.JSONObject(Launcher.settingsGet()));
        Field accounts = FolaApp.class.getDeclaredField("accounts");
        accounts.setAccessible(true);
        accounts.set(app, new org.json.JSONObject(Launcher.accountsState()));
        app.applyThemeFromSettings();
        Field version = FolaApp.class.getDeclaredField("version");
        version.setAccessible(true);
        version.set(app, "0.3.2_1a");
    }

    private DeviceProfile profile(Size size) {
        Configuration configuration = resources.getConfiguration();
        configuration.screenWidthDp = size.widthDp;
        configuration.screenHeightDp = size.heightDp;
        configuration.smallestScreenWidthDp =
                Math.min(size.widthDp, size.heightDp);
        return DeviceProfile.of(resources);
    }

    private FrameLayout root(Size size) {
        FrameLayout root = new FrameLayout(null);
        root.setBackgroundColor(FolaApp.get().theme().background);
        root.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT));
        return root;
    }

    private void renderAll(File dir, Size size) throws Exception {
        // Deterministic calls: the app's worker pool is a two-thread
        // executor on a device, but a parallel pool races the snapshot's
        // flush (a drained barrier does not prove a parallel task posted
        // its UI callback yet). The harness runs every bridge call on the
        // calling thread instead — the fixtures answer inline and each
        // callback posts before the next flush, so every snapshot sees
        // the settled state. The device keeps the real pool.
        try {
            java.lang.reflect.Field field = FolaApp.class.getDeclaredField("workers");
            field.setAccessible(true);
            field.set(FolaApp.get(), new java.util.concurrent.AbstractExecutorService() {
                @Override
                public void execute(Runnable command) {
                    command.run();
                }

                @Override
                public void shutdown() {
                }

                @Override
                public java.util.List<Runnable> shutdownNow() {
                    return java.util.Collections.emptyList();
                }

                @Override
                public boolean isShutdown() {
                    return false;
                }

                @Override
                public boolean isTerminated() {
                    return false;
                }

                @Override
                public boolean awaitTermination(long timeout, java.util.concurrent.TimeUnit unit) {
                    return true;
                }
            });
        } catch (Exception failed) {
            throw new RuntimeException(failed);
        }
        DeviceProfile deviceProfile = profile(size);
        FolaTheme.Spec theme = FolaApp.get().theme();

        // 00 — the storage gate (the public FolaMCData permission card)
        FrameLayout gateRoot = root(size);
        org.fola.folamc.ui.StorageGateView gate =
                org.fola.folamc.ui.StorageGateView.create(activity, 44,
                        new org.fola.folamc.ui.StorageGateView.Resolved() {
                            @Override
                            public void onGateResolved(java.io.File dir, String notice) {
                            }
                        });
        mount(gateRoot, gate, size);
        snapshot(gateRoot, new File(dir, "00-storage-gate.png"));

        // 01 — splash (settled)
        FrameLayout root = root(size);
        SplashView splash = new SplashView(activity, new SplashView.Listener() {
            @Override
            public void onSplashFinished() {
            }
        });
        mount(root, splash, size);
        snapshot(root, new File(dir, "01-splash.png"));
        // splash exits + login beneath
        FrameLayout loginRoot = root(size);
        LoginView login = new LoginView(activity, new LoginView.Listener() {
            @Override
            public void onSignInFinished() {
            }

            @Override
            public void onNotNow() {
            }
        });
        mount(loginRoot, login, size);
        snapshot(loginRoot, new File(dir, "02-login.png"));

        // mode select
        FrameLayout modeRoot = root(size);
        modeRoot.setBackgroundColor(android.graphics.Color.parseColor("#09090C"));
        ModeSelectView modeSelect = new ModeSelectView(activity, deviceProfile,
                new ModeSelectView.Listener() {
                    @Override
                    public void onEngineChosen() {
                    }
                });
        mount(modeRoot, modeSelect, size);
        snapshot(modeRoot, new File(dir, "03-mode-select.png"));

        // main shell + the six tabs (Instances at index 1, nightly-6 parity)
        MainView main = new MainView(activity, deviceProfile);
        main.setSelected(0, false);
        mount(root(size), main, size);
        snapshot(main, new File(dir, "04-home.png"));
        main.setSelected(1, false);
        flush();
        snapshot(main, new File(dir, "05-instances.png"));
        main.openInstanceDetails("modded-packs/sky-factory-5");
        flush();
        // The first open can land on a stale tile cache (the bridge
        // reload runs behind the flush on some profiles) — one retry
        // after the reload drained opens the details for every size.
        if (main.instancesTab() == null
                || main.instancesTab().getViewDetails() == null) {
            main.openInstanceDetails("modded-packs/sky-factory-5");
            flush();
        }
        snapshot(main, new File(dir, "06-instance-details-mods.png"));
        // The Console tab: the wrapped log card + Copy + fullscreen.
        org.fola.folamc.ui.InstanceDetailsView details =
                main.instancesTab().getViewDetails();
        if (details != null) {
            details.setTab(5);
            flush();
            snapshot(main, new File(dir, "06b-instance-details-console.png"));
            // The fullscreen console — its own UI over the whole shell.
            main.openConsoleFullscreen(details);
            flush();
            snapshot(main, new File(dir, "06c-console-fullscreen.png"));
            main.closeConsoleFullscreen();
            flush();
        }
        main.closeDetailsTab();
        main.setSelected(2, false);
        flush();
        snapshot(main, new File(dir, "07-discover.png"));
        main.setSelected(3, false);
        flush();
        snapshot(main, new File(dir, "08-skins.png"));
        main.setSelected(4, false);
        snapshot(main, new File(dir, "09-gallery.png"));
        main.setSelected(5, false);
        snapshot(main, new File(dir, "10-servers.png"));

        // settings picker + sections (phone flow; tablets keep master-detail)
        main.openSettings(SettingsLayer.SECTION_PICKER);
        flush();
        snapshot(main, new File(dir, "09-settings-picker.png"));
        String[] sectionNames = {
                "account", "appearance", "launch", "advanced", "resources",
                "troubleshooting", "java-installation", "minecraft",
                "java-options", "mobile", "graphic-engine",
        };
        int[] sections = {
                SettingsLayer.SECTION_ACCOUNT,
                SettingsLayer.SECTION_APPEARANCE,
                SettingsLayer.SECTION_LAUNCH,
                SettingsLayer.SECTION_ADVANCED,
                SettingsLayer.SECTION_RESOURCES,
                SettingsLayer.SECTION_TROUBLESHOOTING,
                SettingsLayer.SECTION_JAVA_INSTALLATION,
                SettingsLayer.SECTION_MINECRAFT,
                SettingsLayer.SECTION_JAVA_OPTIONS,
                SettingsLayer.SECTION_MOBILE,
                SettingsLayer.SECTION_GRAPHIC_ENGINE,
        };
        for (int i = 0; i < sections.length; i++) {
            main.openSettings(sections[i]);
            flush();
            snapshot(main, new File(dir, String.format("11-settings-%02d-%s.png",
                    i, sectionNames[i])));
        }
        main.closeSettings();
        flush();

        // dialogs over home
        main.setSelected(0, false);
        flush();
        snapshotDialog(dir, size, new CreateInstanceDialog(activity, main),
                "12-dialog-create.png");
        snapshotDialog(dir, size,
                new AddAccountDialog(activity, main, AddAccountDialog.METHOD_MICROSOFT),
                "13-dialog-add-account-ms.png");
        snapshotDialog(dir, size,
                new AddAccountDialog(activity, main, AddAccountDialog.METHOD_OFFLINE),
                "14-dialog-add-account-offline.png");
        snapshotDialog(dir, size,
                new IconEditorDialog(activity, 0xFF6750A4, "deployed_code",
                        new IconEditorDialog.Listener() {
                            @Override
                            public void onIconChosen(int backgroundHex, String symbol) {
                            }
                        }),
                "15-dialog-icon-editor.png");
        snapshotDialog(dir, size,
                new VersionPickerDialog(activity, true, "",
                        new VersionPickerDialog.Listener() {
                            @Override
                            public void onVersionPicked(String versionId) {
                            }
                        }),
                "16-dialog-version-picker.png");
        // nightly-6 parity: the prepare flow, the java picker, the
        // destination dialog (§3.1 / §5 / §8 of the instance plans).
        snapshotDialog(dir, size,
                new PreparingDialog(activity, "vanilla-new-instance",
                        "Vanilla", "Latest", "26.4",
                        new PreparingDialog.Done() {
                            @Override
                            public void onPrepared(String rel, String gameVersion) {
                            }
                        }),
                "17-dialog-preparing.png");
        snapshotDialog(dir, size,
                new JavaPickerDialog(activity, "vanilla-new-instance", "26.4",
                        new Runnable() {
                            @Override
                            public void run() {
                            }
                        }),
                "18-dialog-java-picker.png");
                snapshotDialog(dir, size,
                new DestinationDialog(activity, new DestinationDialog.Picked() {
                    @Override
                    public void onPicked(String group) {
                    }
                }),
                "19-dialog-destination.png");
                // The modpack import + install dialogs (the Upload-a-modpack flow).
        try {
            org.json.JSONObject info = new org.json.JSONObject(
                    "{\"ok\":true,\"format\":\"MRPACK\",\"bundles_jars\":false,"
                            + "\"name\":\"Fabulously Optimized\","
                            + "\"game_version\":\"1.21.1\",\"loader\":\"Fabric\","
                            + "\"loader_version\":\"0.16.9\",\"downloads\":213,"
                            + "\"entries\":48,\"path\":\"/cache/pack.mrpack\"}");
            snapshotDialog(dir, size,
                    new org.fola.folamc.ui.dialogs.ModpackImportDialog(activity, main, info),
                    "20-dialog-modpack-import.png");
            snapshotDialog(dir, size,
                    new org.fola.folamc.ui.dialogs.ModpackInstallDialog(activity, main,
                            "Packs/fabulously-optimized", info),
                            "21-dialog-modpack-install.png");
        } catch (Exception malformed) {
            throw new RuntimeException(malformed);
        }
    }

    private void flush() {
        // The fixtures deliver results inline (Handler shim posts run now),
        // and the launcher worker pool drains before the snapshot — the
        // details view's two-hop call (worker → UI paint) needs both. The
        // pool runs two threads, so a drained no-op does not prove a
        // parallel task posted its UI callback yet — the cycle repeats a
        // few times so every landed post runs before the snapshot.
        for (int i = 0; i < 3; i++) {
            drainWorkers();
            Handler.flush();
        }
    }

    /**
     * Deterministic renders: wait for the launcher worker pool to drain.
     * The pool runs two threads, so awaiting ONE no-op future proves
     * nothing about a parallel task — a barrier of three no-ops (more
     * than the pool's parallelism) awaited in order guarantees every
     * task queued before the barrier finished and posted its UI work.
     */
    private void drainWorkers() {
        try {
            java.lang.reflect.Field field = FolaApp.class.getDeclaredField("workers");
            field.setAccessible(true);
            java.util.concurrent.ExecutorService workers =
                    (java.util.concurrent.ExecutorService) field.get(FolaApp.get());
            java.util.ArrayList<java.util.concurrent.Future<?>> barrier =
                    new java.util.ArrayList<java.util.concurrent.Future<?>>();
            for (int i = 0; i < 3; i++) {
                barrier.add(workers.submit(new Runnable() {
                    @Override
                    public void run() {
                    }
                }));
            }
            for (java.util.concurrent.Future<?> future : barrier) {
                future.get(2, java.util.concurrent.TimeUnit.SECONDS);
            }
        } catch (Exception ignored) {
            // harness only
        }
    }

    private void mount(FrameLayout root, View screen, Size size) {
        root.addView(screen, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT));
    }

    private void snapshot(View root, File out) {
        flush();
        drainWorkers();
        flush();
        int widthPx = Math.max(root.getMeasuredWidth(), root.getLayoutParams() != null
                && root.getLayoutParams().width > 0
                ? root.getLayoutParams().width : 0);
        int width = root.getLayoutParams() != null
                && root.getLayoutParams().width == ViewGroup.LayoutParams.MATCH_PARENT
                ? resources.getDisplayMetrics().widthPixels
                : root.getMeasuredWidth();
        int height = root.getLayoutParams() != null
                && root.getLayoutParams().height == ViewGroup.LayoutParams.MATCH_PARENT
                ? resources.getDisplayMetrics().heightPixels
                : root.getMeasuredHeight();
        root.measure(
                View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY));
        root.layout(0, 0, width, height);
        root.measure(
                View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY));
        root.layout(0, 0, width, height);

        java.awt.image.BufferedImage surface =
                new java.awt.image.BufferedImage(width, height,
                        java.awt.image.BufferedImage.TYPE_INT_ARGB);
        Canvas canvas = new Canvas(surface);
        root.draw(canvas);
        if (System.getProperty("folamc.dump", "").equals(out.getName())) {
            dumpTree(root, 0);
        }
        try {
            javax.imageio.ImageIO.write(surface, "png", out);
            pngIndex++;
        } catch (Exception e) {
            System.err.println("render failed for " + out.getName() + ": " + e);
            e.printStackTrace();
        }
    }

    private static void dumpTree(View view, int depth) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < depth; i++) {
            out.append("  ");
        }
        out.append(view.getClass().getSimpleName())
                .append(" [").append(view.getLeft()).append(',').append(view.getTop())
                .append(' ').append(view.getWidth()).append('x').append(view.getHeight())
                .append("] vis=").append(view.getVisibility())
                .append(" alpha=").append(view.getAlpha());
        if (view instanceof android.widget.TextView) {
            try {
                java.lang.reflect.Field wrappedField = android.widget.TextView.class
                        .getDeclaredField("wrapped");
                wrappedField.setAccessible(true);
                String[] lines = (String[]) wrappedField.get(view);
                out.append(" lines=");
                for (String line : lines != null ? lines : new String[0]) {
                    out.append('[').append(line).append(']');
                }
            } catch (Exception ignored) {
            }
        }
        ViewGroup.LayoutParams rawLp = view.getLayoutParams();
        if (rawLp instanceof android.widget.LinearLayout.LayoutParams) {
            android.widget.LinearLayout.LayoutParams mlp =
                    (android.widget.LinearLayout.LayoutParams) rawLp;
            out.append(" margins=[t").append(mlp.topMargin)
                    .append(" r").append(mlp.rightMargin)
                    .append(" b").append(mlp.bottomMargin)
                    .append(" l").append(mlp.leftMargin).append(']');
        }
        System.out.println(out);
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                dumpTree(group.getChildAt(i), depth + 1);
            }
        }
    }

    private void snapshotDialog(File dir, Size size, Dialog dialog, String name) {
        try {
            dialog.show();
        } catch (Throwable error) {
            System.err.println(name + ": show failed: " + error);
            error.printStackTrace();
            return;
        }
        // Let the dialog's constructor-time loads (group lists, catalogs)
        // land before the snapshot — the flush drains the worker pool and
        // the handler queue so every dialog renders its settled state.
        flush();
        FrameLayout root = root(size);
        if (dialog.getWindow() != null) {
            android.view.Window window = dialog.getWindow();
            View decor = window.getDecorView();
            int width = window.getWidth();
            if (width == ViewGroup.LayoutParams.WRAP_CONTENT) {
                width = ViewGroup.LayoutParams.WRAP_CONTENT;
            }
            int height = window.getHeight();
            if (window.attributes != null && window.attributes.height > 0) {
                height = window.attributes.height;
            }
            root.setBackgroundColor(0x99000000);
            root.addView(decor, new FrameLayout.LayoutParams(width, height,
                    android.view.Gravity.CENTER));
        }
        snapshot(root, new File(dir, name));
    }
}
