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
        return "{\"appearance\":{\"theme\":\"baseline\",\"mode\":\"dark\",\"contrast\":\"standard\"},"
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
}
