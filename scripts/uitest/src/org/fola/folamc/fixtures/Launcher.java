package org.fola.folamc;

/**
 * Harness fixture: the Launcher bridge with realistic responses so every
 * page renders its real content (the device .so answers the same shapes).
 */
public final class Launcher {

    private Launcher() {
    }

    public static String init(String baseDir) {
        return "{}";
    }

    public static String versionInfo() {
        return "{\"launcher\":\"0.3.2_1a\",\"engine\":\"Mobile Java 1.0\"}";
    }

    public static String settingsGet() {
        // The fixture mirrors what the core writes on first start: the
        // Sage-ivory default (the nightly video's green), not Baseline.
        return "{\"appearance\":{\"theme\":\"sage_ivory\",\"mode\":\"dark\",\"contrast\":\"standard\"},"
                + "\"behavior\":{\"default_page\":\"home\",\"keep_open_on_launch\":false},"
                + "\"advanced\":{\"discord_rich_presence\":true,\"discord_client_id\":\"\","
                + "\"show_snapshots_default\":false,\"verbose_logging\":false,\"work_offline\":false},"
                + "\"java\":{\"java_path\":\"\",\"auto_pick_runtime\":true,\"memory_auto\":true,"
                + "\"min_memory_mb\":1024,\"max_memory_mb\":4096,\"perm_gen_mb\":256,\"mangohud\":false},"
                + "\"rust_engine\":{\"renderer\":\"\",\"auto_pick_java_runtime\":true,"
                + "\"memory_mb\":4096,\"resolution_scale\":100,\"jvm_args\":\"\",\"renderer_env\":\"\","
                + "\"skip_integrity_check\":false,\"version_isolation\":true},"
                + "\"launcher\":{\"updates_channel\":\"stable\"}}";
    }

    public static String settingsApply(String settingsJson) {
        return "{\"ok\":true}";
    }

    public static String accountsState() {
        return "{\"kind\":\"Microsoft\",\"username\":\"Ari\",\"status\":\"Ready\","
                + "\"status_dot\":\"#4ADE80\",\"saved\":["
                + "{\"name\":\"Ari\",\"kind\":\"Microsoft\"},"
                + "{\"name\":\"Efe\",\"kind\":\"Ely.by\"}]}";
    }

    public static String accountSwitch(String name) {
        return "{\"ok\":true}";
    }

    public static String accountSignOut() {
        return "{\"ok\":true}";
    }

    public static String sessionRefresh() {
        return "{\"ok\":true}";
    }

    public static String authStartDeviceCode() {
        return "{\"user_code\":\"A1B2C3D4E\",\"interval\":5,\"verification_uri\":\"microsoft.com/link\"}";
    }

    public static String authPollDeviceCode(String deviceCode) {
        return "{\"state\":\"pending\"}";
    }

    public static String elybyLogin(String user, String pass, String otp) {
        return "{\"ok\":true,\"username\":\"" + user + "\"}";
    }

    public static String offlineProfile(String name) {
        return "{\"ok\":true,\"username\":\"" + name + "\"}";
    }

    public static String instancesList() {
        return "["
                + "{\"name\":\"Sky Factory 5\",\"loader\":\"Fabric\",\"game_version\":\"1.21.4\","
                + "\"created_at\":\"2026-12-18T10:00:00Z\",\"icon_bg\":\"#28418F\"},"
                + "{\"name\":\"Create: Above & Beyond\",\"loader\":\"Forge\",\"game_version\":\"1.20.1\","
                + "\"created_at\":\"2026-11-30T09:00:00Z\",\"icon_bg\":\"#7A261E\"},"
                + "{\"name\":\"Vanilla survival\",\"loader\":\"Vanilla\",\"game_version\":\"26.4\","
                + "\"created_at\":\"2026-10-04T12:00:00Z\",\"icon_bg\":\"#2E7D32\"},"
                + "{\"name\":\"All of Fabric 9\",\"loader\":\"Fabric\",\"game_version\":\"1.21.1\","
                + "\"created_at\":\"2026-09-14T08:00:00Z\",\"icon_bg\":\"#6750A4\"}"
                + "]";
    }

    public static String instanceCreate(String instanceConfigJson) {
        return "{\"ok\":true}";
    }

    public static String instancesImport(String pathsJson) {
        return "{\"ok\":true}";
    }

    public static String catalogState() {
        return "{\"ok\":true}";
    }

    public static String catalogVersions() {
        return "{\"versions\":["
                + "{\"id\":\"26.4\",\"kind\":\"release\"},{\"id\":\"26.3\",\"kind\":\"release\"},"
                + "{\"id\":\"26.2\",\"kind\":\"release\"},{\"id\":\"26.1\",\"kind\":\"release\"},"
                + "{\"id\":\"1.21.4\",\"kind\":\"release\"},{\"id\":\"1.21.3\",\"kind\":\"release\"},"
                + "{\"id\":\"1.21.1\",\"kind\":\"release\"},{\"id\":\"1.20.1\",\"kind\":\"release\"},"
                + "{\"id\":\"26w46a\",\"kind\":\"snapshot\"}"
                + "]}";
    }

    public static String catalogLoaders(String loader, String gameVersion) {
        return "{\"builds\":[\"0.17.2\",\"0.16.14\",\"0.16.9\"]}";
    }

    public static String catalogFetchAll() {
        return "{\"ok\":true}";
    }

    public static String catalogSearch(String query) {
        return catalogItems("modrinth", "mod");
    }

    public static String catalogItems(String source, String kind) {
        String[] items = {
                item("Sodium", "journerRadius", "A modern rendering engine that "
                        + "improves frame rates and reduces stuttering.",
                        4_120_000L, 38_400L, "modrinth", "mod", "2026-11-20T00:00:00Z"),
                item("Create", "simibubi", "A mod that adds tools and decorative "
                        + "blocks with rotational kinetic power.",
                        2_310_000L, 24_100L, "modrinth", "mod", "2026-10-02T00:00:00Z"),
                item("Distant Horizons", "jamesSeibel", "A LOD mod that adds a "
                        + "level of detail system for far away terrain.",
                        1_004_500L, 19_800L, "modrinth", "mod", "2026-09-18T00:00:00Z"),
                item("JourneyMap", "techbrew", "Real-time mapping for Minecraft "
                        + "in-game or in a web browser.",
                        986_000L, 12_300L, "curseforge", "mod", "2026-08-11T00:00:00Z"),
                item("Farmer's Delight", "vectorwing", "A cozy expansion of farming "
                        + "and cooking with rustic recipes.",
                        842_000L, 11_000L, "modrinth", "mod", "2026-07-30T00:00:00Z"),
                item("Iris Shaders", "coderbot", "A shader loader that supports "
                        + "the OptiFine shader format.",
                        3_010_000L, 30_200L, "modrinth", "mod", "2026-12-01T00:00:00Z"),
        };
        StringBuilder out = new StringBuilder("{\"items\":[");
        for (int i = 0; i < items.length; i++) {
            if (i > 0) {
                out.append(',');
            }
            out.append(items[i]);
        }
        out.append("]}");
        return out.toString();
    }

    private static String item(String title, String author, String description,
                               long downloads, long follows, String source,
                               String kind, String updated) {
        return "{\"title\":\"" + title + "\",\"author\":\"" + author + "\","
                + "\"description\":\"" + description + "\","
                + "\"downloads\":" + downloads + ",\"follows\":" + follows + ","
                + "\"source\":\"" + source + "\",\"kind\":\"" + kind + "\","
                + "\"icon_url\":\"\",\"updated_at\":\"" + updated + "\","
                + "\"created_at\":\"" + updated + "\"}";
    }

    public static String catalogIconPath(String url) {
        return "{\"path\":\"\"}";
    }

    public static String clientJars() {
        return "{\"jars\":["
                + "{\"name\":\"1.21.4\",\"bytes\":25731},"
                + "{\"name\":\"1.20.1\",\"bytes\":23114}"
                + "]}";
    }

    public static String clientJarDownload(String version) {
        return "{\"ok\":true}";
    }

    public static String clientJarDelete(String name) {
        return "{\"ok\":true}";
    }

    public static String storageScan() {
        return "{\"instances\":1073741824,\"assets\":2147483648,"
                + "\"catalog\":107374182,\"total\":3328599654}";
    }

    public static String repairFolders() {
        return "{\"ok\":true}";
    }

    public static String javaRuntimeInfo() {
        return "{\"found\":false,\"mobile_note\":\"Using the embedded mobile runtime\",\"data_dir\":\"/data/user/0/org.fola.folamc/files\"}";
    }

    public static String cacheClear(String kind) {
        return "{\"ok\":true}";
    }

    // ── the Instances tab + details + JavaManager (nightly-6 parity) ──────

    private static String cfg(String name, String loader, String version,
                              String created, String bg, boolean prepared) {
        return "{\"name\":\"" + name + "\",\"engine\":\"java\",\"loader\":\"" + loader
                + "\",\"game_version\":\"" + version + "\",\"loader_version\":\"Latest\","
                + "\"created_at\":\"" + created + "\",\"icon_bg\":\"" + bg + "\","
                + "\"icon_symbol\":\"deployed_code\",\"prepared\":" + prepared
                + ",\"processors_pending\":false}";
    }

    public static String instancesListTiles() {
        return "{\"tiles\":["
                + "{\"rel\":\"modded-packs/sky-factory-5\",\"group\":\"Modded packs\",\"cfg\":"
                + cfg("Sky Factory 5", "Fabric", "1.21.4", "2026-12-18T10:00:00Z", "#28418F", true) + "},"
                + "{\"rel\":\"create/create-above-and-beyond\",\"group\":\"Create\",\"cfg\":"
                + cfg("Create: Above & Beyond", "Forge", "1.20.1", "2026-11-30T09:00:00Z", "#7A261E", false) + "},"
                + "{\"rel\":\"vanilla-survival\",\"group\":null,\"cfg\":"
                + cfg("Vanilla survival", "Vanilla", "26.4", "2026-10-04T12:00:00Z", "#2E7D32", true) + "},"
                + "{\"rel\":\"modded-packs/all-of-fabric-9\",\"group\":\"Modded packs\",\"cfg\":"
                + cfg("All of Fabric 9", "Fabric", "1.21.1", "2026-09-14T08:00:00Z", "#6750A4", true) + "}"
                + "]}";
    }

    public static String layoutGet() {
        return "{\"groups\":["
                + "{\"id\":\"modded-packs\",\"name\":\"Modded packs\",\"collapsed\":false},"
                + "{\"id\":\"create\",\"name\":\"Create\",\"collapsed\":false}"
                + "],\"order\":[\"sky-factory-5\",\"all-of-fabric-9\",\"create-above-and-beyond\","
                + "\"vanilla-survival\"],\"group_of\":{"
                + "\"sky-factory-5\":\"modded-packs\",\"all-of-fabric-9\":\"modded-packs\","
                + "\"create-above-and-beyond\":\"create\"}}";
    }

    public static String groupCreate(String name) {
        return "{\"ok\":true,\"notice\":\"Group " + name + " created\"}";
    }

    public static String groupDelete(String name) {
        return "{\"ok\":true,\"notice\":\"Group " + name
                + " deleted — its tiles moved to No group\"}";
    }

    public static String groupToggleCollapse(String name) {
        return "{\"ok\":true}";
    }

    public static String groupReorder(String namesJson) {
        return "{\"ok\":true}";
    }

    public static String tileMoveToGroup(String rel, String groupJson) {
        return "{\"ok\":true,\"notice\":\"Moved into the group\"}";
    }

    public static String tileDelete(String rel) {
        return "{\"ok\":true,\"notice\":\"Deleted\"}";
    }

    public static String tileMoveBefore(String slug, String target) {
        return "{\"ok\":true}";
    }

    public static String instanceCreateInGroup(String cfgJson, String groupJson) {
        return "{\"ok\":true,\"rel\":\"vanilla-new-instance\"}";
    }

    public static String instancePrepareStart(String rel, String loader,
                                              String loaderVersion, String gameVersion) {
        return "{\"ok\":true,\"started\":true}";
    }

    public static String prepareStatus() {
        return "{\"rel\":\"vanilla-new-instance\",\"flow\":\"vanilla\","
                + "\"game_version\":\"26.4\",\"running\":true,\"done\":false,\"error\":null,"
                + "\"steps\":["
                + "{\"label\":\"Download Minecraft 26.4 jar\",\"state\":\"done\",\"fraction\":1.0},"
                + "{\"label\":\"Download the Minecraft index\",\"state\":\"running\",\"fraction\":0.5},"
                + "{\"label\":\"Download assets into objects\",\"state\":\"pending\",\"fraction\":0.0}"
                + "]}";
    }

    public static String javaPickerCheck(String rel, String gameVersion) {
        return "{\"rel\":\"" + rel + "\",\"game_version\":\"" + gameVersion + "\","
                + "\"wanted_major\":25,\"show\":true,"
                + "\"recommended\":["
                + "{\"provider\":\"mojang\",\"version\":\"25.0.5\",\"size_mib\":0},"
                + "{\"provider\":\"azul\",\"version\":\"25.0.5\",\"size_mib\":0},"
                + "{\"provider\":\"adoptium\",\"version\":\"25.0.5\",\"size_mib\":49}"
                + "]}";
    }

    public static String javaSourcesGet() {
        return javaSources();
    }

    public static String javaSourcesRefresh() {
        return javaSources();
    }

    private static String javaSources() {
        return "{\"stale\":false,\"providers\":[\"mojang\",\"azul\",\"adoptium\"],"
                + "\"offers\":["
                + "{\"provider\":\"mojang\",\"version\":\"25.0.5\",\"size_mib\":0},"
                + "{\"provider\":\"azul\",\"version\":\"26.0.2\",\"size_mib\":0},"
                + "{\"provider\":\"adoptium\",\"version\":\"26.0.2\",\"size_mib\":49}"
                + "]}";
    }

    public static String javaDownloaded() {
        return "{\"javas\":[{\"provider\":\"azul\",\"version\":\"21.0.3\","
                + "\"size_mib\":185,\"location\":\"java/azul-21.0.3\","
                + "\"exe\":\"/data/…/JavaManager/java/azul-21.0.3/bin/java\"}]}";
    }

    public static String javaInstallStart(String provider, String version) {
        return "{\"ok\":true,\"started\":true}";
    }

    public static String javaInstallStatus() {
        return "{\"running\":false,\"provider\":\"azul\",\"version\":\"21.0.3\","
                + "\"fraction\":1.0,\"done\":1,\"total\":1,"
                + "\"result\":{\"version\":\"21.0.3\",\"exe\":\"/data/…/bin/java\"},"
                + "\"error\":null}";
    }

    public static String instanceSetJava(String rel, String pathJson) {
        return "{\"ok\":true}";
    }

    public static String javaUninstall(String provider, String version) {
        return "{\"ok\":true,\"removed\":true}";
    }


    // ── game launch + the engine runtimes (the Play flow) ────────────

    public static String gameLaunch(String rel) {
        return "{\"ok\":true,\"started\":true}";
    }

    public static String gameStatus() {
        return "{\"running\":true,\"phase\":\"running\",\"rel\":\"vanilla-1-21-4\","
                + "\"name\":\"Vanilla 1.21.4\",\"jre\":\"jre-21\","
                + "\"log\":\"/data/…/logs/engine.log\","
                + "\"renderer_fallback\":false,\"message\":\"\"}";
    }

    public static String gameLogTail(int lines) {
        return "{\"lines\":["
                + "\"[21:30:01] [main/INFO]: Environment: Environment[sessionHost=…\","
                + "\"[21:30:02] [main/INFO]: Setting user: Steve\","
                + "\"[21:30:04] [Render thread/INFO]: Backend library: LWJGL version 3.3.3\","
                + "\"[21:30:05] [Render thread/INFO]: Reloading ResourceManager\","
                + "\"[21:30:08] [Render thread/INFO]: OpenAL initialized on device\""
                + "]}";
    }

    public static String gameStop() {
        return "{\"ok\":true}";
    }

    public static String gameSetSurface(long handle) {
        return "{\"ok\":true,\"surface\":" + handle + "}";
    }

    /** Harness shim: the object form of the surface hand-off (a live
     * {@link android.view.Surface} parks as handle 1, null forgets). */
    public static String gameSetSurfaceObject(android.view.Surface surface) {
        return "{\"ok\":true,\"surface\":" + (surface != null ? 1 : 0) + "}";
    }

    /** Harness shim: Discord presence is optional sugar — always ok. */
    public static String discordSetScreen(String screen, String detail) {
        return "{\"ok\":true}";
    }

    public static String discordShutdown() {
        return "{\"ok\":true}";
    }

    /** Harness shim: the engine pick's launcher.conf write always lands. */
    public static String confSetEnginepageSelected(boolean java) {
        return "{\"ok\":true}";
    }

    public static String engineBundles() {
        return "{\"bundles\":["
                + "{\"id\":\"jre-8\",\"version\":\"1.8.0_482\",\"installed\":false,"
                + "\"size_mib\":0,\"needed_for\":\"Minecraft \\u2264 1.16.5\",\"download_mib\":13},"
                + "{\"id\":\"jre-17\",\"version\":\"17.0.21.1\",\"installed\":false,"
                + "\"size_mib\":0,\"needed_for\":\"Minecraft 1.17 - 1.20.4\",\"download_mib\":21},"
                + "{\"id\":\"jre-21\",\"version\":\"21.0.13.1\",\"installed\":true,"
                + "\"size_mib\":74,\"needed_for\":\"Minecraft 1.20.5 and newer\",\"download_mib\":23},"
                + "{\"id\":\"jre-25\",\"version\":\"25.0.6\",\"installed\":false,"
                + "\"size_mib\":0,\"needed_for\":\"The newest Minecraft snapshots\",\"download_mib\":36}"
                + "]}";
    }

    public static String engineInstallStart(String id) {
        return "{\"ok\":true}";
    }

    public static String engineInstallStatus() {
        return "{\"running\":false,\"id\":\"jre-17\",\"done\":21500000,"
                + "\"total\":21500000,\"fraction\":1.0,\"error\":null}";
    }

    public static String engineUninstall(String id) {
        return "{\"ok\":true,\"removed\":true,\"bundles\":[]}";
    }

    private static String entry(String name, boolean isDir, long bytes, String category) {
        return "{\"name\":\"" + name + "\",\"is_dir\":" + isDir + ",\"bytes\":" + bytes
                + ",\"category\":\"" + category + "\"}";
    }

    public static String instanceDetails(String rel) {
        return "{\"mc_exists\":true,"
                + "\"mods\":["
                + entry("sodium-0.6.0.jar", false, 1_920_000, "Mod") + ","
                + entry("create-6.0.jar", false, 24_100_000, "Mod") + ","
                + entry("iris-1.8.jar", false, 3_010_000, "Mod")
                + "],"
                + "\"resourcepacks\":[" + entry("Faithful-32x.zip", false, 18_400_000, "Resource pack") + "],"
                + "\"shaderpacks\":[" + entry("Complementary.r5.zip", false, 6_200_000, "Shader pack") + "],"
                + "\"world\":["
                + entry("Survival", true, 184_000_000, "World") + ","
                + entry("Creative", true, 96_000_000, "World")
                + "],"
                + "\"screenshots\":["
                + entry("2026-12-19_21.04.11.png", false, 2_400_000, "Screenshot") + ","
                + entry("2026-12-19_21.10.52.png", false, 1_900_000, "Screenshot")
                + "],"
                + "\"content\":["
                + entry("sodium-0.6.0.jar", false, 1_920_000, "Mod") + ","
                + entry("Faithful-32x.zip", false, 18_400_000, "Resource pack") + ","
                + entry("Survival", true, 184_000_000, "World")
                + "],"
                + "\"console\":{\"file\":\"latest.log\",\"bytes\":53119,\"lines\":["
                + "\"[21:12:02] [Render thread/INFO]: Sound engine started\","
                + "\"[21:12:02] [Render thread/INFO]: Created: 1024x512x4 minecraft:textures/atlas/blocks.png\","
                + "\"[21:12:03] [Render thread/INFO]: Opened the save Survival\","
                + "\"[21:12:04] [Server thread/INFO]: Preparing start region for level minecraft:overworld\","
                + "\"[21:12:05] [Render thread/INFO]: Loaded 1294 advancements\","
                + "\"[21:12:06] [main/INFO]: java -cp /storage/emulated/0/FolaMCData/assets/maven/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar:/storage/emulated/0/FolaMCData/assets/maven/com/google/guava/guava/32.1.2-jre/guava-32.1.2-jre.jar:/storage/emulated/0/FolaMCData/assets/versions/client-1.20.4.jar net.minecraft.client.main.Main\","
                + "\"[FolaMC] Session ended with code 0\""
                + "]}}";
    }

    public static String instanceImportContent(String rel, String category,
                                               String pathsJson) {
        return "{\"ok\":true,\"imported\":1}";
    }

    public static String instanceDeleteEntry(String rel, String category, String name) {
        return "{\"ok\":true,\"notice\":\"Deleted " + name + "\"}";
    }

    // ── the mod page, updates, export, updater, live search, profile ──────
    // (the bridge methods added with the parity work — same shapes as the
    // device .so answers)

    public static String modFiles(String source, String projectId) {
        return "{\"files\":[{\"label\":\"1.0.0\",\"filename\":\"fabric-example-1.0.0.jar\","
                + "\"url\":\"https://example.com/fabric-example-1.0.0.jar\",\"size\":123456,"
                + "\"game_versions\":[\"1.20.4\"],\"loaders\":[\"fabric\"],"
                + "\"date_published\":\"2026-12-01T00:00:00Z\",\"downloads\":42000}],"
                + "\"game_versions\":[\"1.20.4\"],\"loaders\":[\"fabric\"]}";
    }

    public static String modInstall(String rel, String kind, String fileJson, String originJson) {
        return "{\"ok\":true,\"path\":\"mods/fabric-example-1.0.0.jar\"}";
    }

    public static String modUpdatesCheck(String rel) {
        return "{\"updates\":[{\"filename\":\"fabric-example-1.0.0.jar\",\"current\":\"1.0.0\","
                + "\"file\":{\"label\":\"1.0.1\",\"filename\":\"fabric-example-1.0.1.jar\","
                + "\"url\":\"https://example.com/fabric-example-1.0.1.jar\",\"size\":123999,"
                + "\"game_versions\":[\"1.20.4\"],\"loaders\":[\"fabric\"],"
                + "\"date_published\":\"2026-12-10T00:00:00Z\",\"downloads\":43000},"
                + "\"source\":\"modrinth\",\"project_id\":\"AABBCCDD\"}]}";
    }

    public static String modUpdateApply(String rel, String filename) {
        return "{\"ok\":true,\"label\":\"1.0.1\"}";
    }

    public static String instanceExport(String rel, String format, String sectionsJson, String destPath) {
        return "{\"ok\":true,\"path\":\"" + destPath + "\",\"name\":\"export.zip\",\"bytes\":2048}";
    }

    public static String launcherUpdateCheck() {
        return "{\"current\":\"23.12.26/1\",\"latest\":\"23.12.26/1\",\"latest_verid\":1,"
                + "\"outdated\":false,\"artifact\":\"\",\"release_date\":\"\"}";
    }

    public static String launcherUpdateDownload() {
        return "{\"ok\":true,\"path\":\"update/folamc.apk\",\"name\":\"FolaMC-23.12.26-1.apk\",\"bytes\":1048576}";
    }

    public static String searchLive(String source, String kind, String query) {
        return "{\"total\":1,\"items\":[{\"title\":\"Fabric Example\",\"description\":\"A fabric mod\","
                + "\"author\":\"Ari\",\"downloads\":42000,\"follows\":1300,\"icon_url\":\"\"}]}";
    }

    public static String profileGet(String rel) {
        return "{\"profile\":{\"ICON\":\"\",\"NAME\":\"Vanilla 1.0\",\"CLIENT_JAR_FILE\":\"\","
                + "\"INDEX\":1,\"LWJGL\":\"\",\"LOG\":\"\"},\"loader\":\"\",\"loader_version\":\"\"}";
    }

    public static String profileSave(String rel, String profileJson) {
        return "{\"ok\":true}";
    }

    // ── the desktop parity extras (dominant color, java warning) ─────────

    public static String catalogDominantIconColor(String url) {
        return "{\"hex\":\"#7A5AF8\"}";
    }

    public static String javaHomeWarning() {
        return "{\"show\":false}";
    }

    // ── modpack import + launcher import (the create dialog's flows) ──────

    public static String modpackInspect(String path) {
        return "{\"ok\":true,\"format\":\"MRPACK\",\"bundles_jars\":false,"
                + "\"name\":\"Fabulously Optimized\",\"game_version\":\"1.21.1\","
                + "\"loader\":\"Fabric\",\"loader_version\":\"0.16.9\","
                + "\"downloads\":213,\"entries\":48,\"path\":\"" + path + "\"}";
    }

    public static String modpackInstallStart(String cfgJson, String groupJson, String path) {
        return "{\"ok\":true,\"rel\":\"Packs/fabulously-optimized\","
                + "\"name\":\"Fabulously Optimized\"}";
    }

    public static String modpackInstallStatus() {
        return "{\"running\":false,\"stage\":\"Modpack content installed\","
                + "\"done\":213,\"total\":213,\"fraction\":1.0,"
                + "\"rel\":\"Packs/fabulously-optimized\","
                + "\"name\":\"Fabulously Optimized\",\"game_version\":\"1.21.1\","
                + "\"loader\":\"Fabric\",\"loader_version\":\"0.16.9\","
                + "\"report\":{\"extracted\":48,\"downloaded\":165,\"skipped_no_url\":0,"
                + "\"warnings\":[]}}";
    }

    // ── the Rust engine (Horizon) on this device ─────────────────────

    public static String rustEngineState() {
        return "{\"installed_version\":\"0.1.0\","
                + "\"latest\":{\"version\":\"0.1.1\",\"date\":\"2026-12-28\",\"size\":\"38 MB\"},"
                + "\"source\":\"FolaMC\",\"package\":\"org.fola.horizon\","
                + "\"latest_url\":\"folamc://rust-engine/0.1.1\"}";
    }

    public static String rustEngineInstallStart(String version) {
        return "{\"ok\":true,\"version\":\"" + version + "\"}";
    }

    public static String rustEngineInstallStatus() {
        return "{\"version\":\"0.1.1\",\"running\":false,\"done\":38,\"total\":38,"
                + "\"fraction\":1.0,\"error\":\"\"}";
    }

    public static String rustEngineApk(String version) {
        return "{\"apk\":\"\"}";
    }

    public static String gameInputState() {
        return "{\"captured\":false}";
    }

}
