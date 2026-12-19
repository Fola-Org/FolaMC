# FolaMC session plan — the data folder becomes `folamc/`, a JavaManager for managed Javas, "Preparing …" install dialogs with a Java picker, and the Instances tab with draggable tile groups

Date: 2026-12-19. Commit series: **Nightly 19.12.26/32** (main, this dplan)
with sub-commits **32-1 … 32-9**. Baseline before this session:
`19.12.26/31-3` (`859ccff`), desktop `cargo check` clean.

## Rules from the prompt (fixed constraints)

- Same PAT as the previous sessions (xREJENx owns Fola-Org). Push straight
  to `main`; if a push is refused, retry PAT-only.
- Commit headers: `dd.mm.yy/number`; the last main series was
  `19.12.26/31`, so this session is **`19.12.26/32`** with sub-commits
  `32-1`, `32-2`, ….
- Write this plan into `dplan/` BEFORE starting any implementation (this
  file is that plan).
- Desktop `cargo check` must stay clean at every sub-commit boundary;
  `cargo test` for launcher-core and mobile-java must stay green.
- `DAYZ_MC_HOME` keeps working as the data-root override (it is the
  documented env). This session adds `FOLAMC_HOME` as an alias so the
  variable matches the new folder name; both are read, `FOLAMC_HOME` wins.

### Commit rule (added at implementation time, supersedes the series above)

> COMMIT TYPE: nightly / #release / #test — a `#` prefix disables a type;
> if every type is disabled the commit is `unknown`. Commits are numeric
> ids carrying the active type as a prefix (`nightly-1`, `nightly-2`, …)
> and **all work of this session merges into ONE commit** — no
> `32-1 / 32-2 / …` sub-commit series anymore.

This session therefore lands as a single **`nightly-1`** commit; the
§7 sequence below becomes a checklist inside that one commit, not
separate commits.

## The prompt

> create md plan file super detailed name was summarize from my sentence, so first the folder data folder location should be same but the name change from dayz-mc/ to folamc/ while keep everything inside folder the same, change the engine page top left from DayzDC to FolaMC, now inside FolaMC/ make a folder called JavaManager/ this java manager is for stored java installation **To run java**
>
> [Downloaded.json / javasource.json schema — providers Mojang / Azul / Adoptium; `JavaManager/java/<downloaded and extracted java>/` is the install root]
>
> [Vanilla: close the create dialog, pop "Preparing Minecraft" with 3 steps + Material 3 Expressive progress; then a popup "Do you want to install java" showing Mojang / Azul / Adoptium with the recommended version]
>
> [Fabric: "Preparing Fabric" — download the loader jar, check the vanilla index (do Vanilla step 2 if missing), check the vanilla jar (do Vanilla step 1 if missing); then the same finalize step as Vanilla]
>
> [NeoForge and Forge: same as Fabric, different name and source]
>
> orrr — All four mod loaders install their core .jar binaries into `libraries/` with Maven coordinates, with profile metadata in `versions/` or `meta/` and mods in `mods/`. [Prism-style table for Fabric / Forge / NeoForge / Quilt.] Always remember `libraries` = `launcher/assets/download/` in FolaMC. Map Prism Launcher's management of modloader and vanilla onto our launcher.
>
> [IMAGE 5: a new "Instance" tab with a folder icon; tiles open the instance menu; groups via "Create group"; drag tiles like Windows 8 / 8.1; delete a group by right-clicking its header bar and choosing Delete (the tile becomes groupless at the bottom); collapse/expand a group by right-click; reorder groups via right-click, "Edit Group List", a long banner list you hold-and-drag to reorder with auto-snap]

## 0. Decisions this plan commits to (the prompt leaves these open)

| Prompt leaves open | Decision |
| :--- | :--- |
| Literal loader paths (`net/fabricmc/fabric-loader/<v>/fabric-<v>.jar`) vs the "orrr" Prism-style `libraries/` mapping | **Prism-style Maven mapping under `launcher/assets/download/`.** The literal paths in the prompt miss the artifact segment, so the canonical `group/artifact/version/artifact-version.jar` form is used (`…/fabric-loader/0.20.1/fabric-loader-0.20.1.jar`). The existing helper `config::maven_jar_path` already produces exactly this layout. |
| Quilt has no image, but is in the loader set | Quilt gets the same "Preparing Quilt" flow as Fabric (Modrinth/Quilt Meta loader-version list, Maven coordinates from the table). |
| When the Java picker appears | It is a **second dialog**, opened when the "Preparing …" dialog closes successfully. Skipping it keeps the instance; Java can be installed later from Settings ▸ Java install. |
| Which Java an instance uses | The instance records the Java it was prepared with (`java_path` in `instance.json`; empty = "use the launcher's detected runtime"). |
| Old `dayz-mc/` data | Renamed in place to `folamc/` on first start (§1.4). Nothing is deleted. |
| Forge's jar "from NeoForge" | Forge artifacts are published on Maven Central under `net.minecraftforge`, not on the NeoForge repo — the plan uses the real Forge source so the download succeeds. |

## 1. Data folder rename `dayz-mc` → `folamc`

### 1.1 Scope

The platform data dir keeps its exact location and resolution rule
(`data::data_dir()`; `FOLAMC_HOME` / `DAYZ_MC_HOME` override; Windows
`%APPDATA%`, Linux `$XDG_DATA_HOME` with `~/.local/share` fallback,
macOS `~/Library/Application Support`). **Only the leaf folder name
changes**: `dayz-mc` → `folamc`. Everything inside stays identical:

```
folamc/                              (was dayz-mc/)
├── launcher.conf
├── settings.json
├── Users/
│   ├── login_session.json
│   └── stored_session.json
└── launcher/
    ├── java/instances/<slug>/instance.json
    ├── rust/instances/
    ├── assets/{indexes,objects,download}/
    └── html/  (+ html/icons/)
```

Plus the one new top-level folder (§2): `folamc/JavaManager/`.

### 1.2 Code touched

| File | Change |
| :--- | :--- |
| `src/lib/launcher-core/src/data.rs:49` | `p.push("dayz-mc")` → `p.push("folamc")`; module doc lines 1–5 and the `data_dir` doc comment updated. |
| `src/lib/launcher-core/src/data.rs` | `FOLAMC_HOME` env read before `DAYZ_MC_HOME`. |
| `src/lib/launcher-core/src/config.rs` | Module doc tree (`dayz-mc/` → `folamc/`) and every `/// .../dayz-mc/launcher…` doc comment. |
| `src/lib/launcher-core/src/auth.rs:343, 468, 498` | Log/message strings `dayz-mc/Users/` → `folamc/Users/`. |
| `src/lib/launcher-core/src/java/catalog.rs:3, 599` | Doc comment; User-Agent `DayzMC/0.1 (Material 3 launcher)` → `FolaMC/<version> (Material 3 launcher)`. |
| `src/main.rs:137` | Comment. |
| `src/android/lib/mobile-java/src/provision.rs:4, 25–29` | Doc tree (`DayzMC data folder`, `dayz-mc/` → `folamc/`). |
| `src/android/lib/mobile-java/src/launcher_jni.rs:5`, `catalog.rs:138` | Comments. |
| `Docs/data/DATA_FOLDER.md`, `Docs/README.md`, `README.md` | Paths updated; `FOLAMC_HOME` documented. |

Out of scope: the `dayzmc-mobile-java` crate and
`libdayzmc_mobile_java.so` — the library name is hard-coded on the Java
side (`System.loadLibrary`), so renaming it breaks the APK shell. Left
for a later session (§9).

### 1.3 Engine page top-left "DayzDC" → "FolaMC"

The engine-select page is `src/lib/modeselect/mod.rs`; the window title
and shell topbar come from `src/ui/root.rs` and `src/app.rs`. Every
user-visible "Dayz" string becomes "FolaMC" (title bar, topbar brand,
the "Starting … launcher" log line). The log target `dayz_horizon_m3`
(the crate name in `Cargo.toml`) and the binary name are **not**
renamed — the `DAYZ_MC_LOG` default filters in `src/main.rs` key on it;
renaming the crate is a separate session (§9).

### 1.4 Migrating an existing `dayz-mc/` folder

`data::ensure_initialized()` runs at startup (`src/main.rs:137`). It
gains one step **before** creating anything: if `folamc/` does not exist
and `dayz-mc/` does, rename `dayz-mc` → `folamc` (`fs::rename`). On
failure (cross-device, permissions) fall back to copying the tree; if
that fails too, log and use a fresh `folamc/` — the old folder is never
deleted. One INFO line records the migration.

### 1.5 Verification

- Unit test in `data.rs`: with `FOLAMC_HOME` set to a temp dir, the data
  dir is `<tmp>/folamc` and `ensure_layout()` creates the tree.
- Unit test: a temp dir holding `dayz-mc/launcher.conf` is migrated to
  `folamc/launcher.conf` with byte-identical contents.
- `grep -rn "dayz-mc" src Docs README.md` returns nothing except the
  migration code and its comment.

## 2. JavaManager — managed Java installations

### 2.1 Layout

```
folamc/JavaManager/
├── downloaded.json          what is installed (written by the launcher)
├── javasource.json          what the three providers offer (fetched cache)
└── java/
    ├── mojang-java-17.0.8/             one folder per installed Java
    ├── azul-zulu17.54.21-ca-jdk17.0.9/
    └── adoptium-temurin-17.0.9+9/
```

`downloaded.json` and `javasource.json` live at the **root** of
`JavaManager/`. The prompt's "TOTAL FILE" block lists them under
`html/`, but `launcher/html/` is the cache for *Minecraft* catalog JSON;
mixing Java catalogs in there would blur the two caches. The plan keeps
them next to the Javas they describe, and Settings reads them from
there. *(Flagged for confirmation in §9.)*

### 2.2 `downloaded.json`

```json
{
  "java": {
    "installed": {
      "mojang": {
        "17.0.8": { "location": "java/mojang-java-17.0.8", "size": 300 }
      },
      "azul": {
        "17.0.9": { "location": "java/azul-zulu17.54.21-ca-jdk17.0.9", "size": 305 }
      },
      "adoptium": {
        "17.0.9": { "location": "java/adoptium-temurin-17.0.9+9", "size": 298 }
      }
    }
  }
}
```

- Keys under `installed` are the three providers; keys under a provider
  are the Java version (`17.0.9` — the `java -version` number, not the
  vendor build string).
- `location` is **relative to `JavaManager/`**, so the whole data folder
  stays movable; the launcher joins it to `JavaManager/` at use time.
- `size` is the folder's total in **MiB** (whole number, measured after
  extraction).
- The folder on disk contains `bin/java[.exe]` (or
  `Contents/Home/bin/java` inside a macOS bundle — resolved by a small
  `java_exe()` helper).

### 2.3 `javasource.json`

Same shape with `installed` → `source`; each entry carries
`downloadlink`, `version`, `size` (MiB):

```json
{
  "java": {
    "source": {
      "mojang": {
        "17.0.8": {
          "downloadlink": "https://piston-meta.mojang.com/v1/products/java-runtime/…/java-runtime-gamma.zip",
          "version": "17.0.8",
          "size": 300
        }
      },
      "azul": {
        "17.0.9": {
          "downloadlink": "https://cdn.azul.com/zulu/bin/zulu17.54.21-ca-jdk17.0.9-linux_x64.tar.gz",
          "version": "17.0.9",
          "size": 305
        }
      },
      "adoptium": {
        "17.0.9": {
          "downloadlink": "https://api.adoptium.net/v3/binary/latest/17/ga/linux/x64/jdk/hotspot/normal/eclipse",
          "version": "17.0.9",
          "size": 298
        }
      }
    }
  }
}
```

Refreshed by the launcher (Settings ▸ Java install ▸ "Refresh sources",
and lazily when the picker opens and the file is older than 24 h). The
three sources:

| Provider | Catalog | Archive |
| :--- | :--- | :--- |
| Mojang | `https://piston-meta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c78cd4e68897468292/manifest.json` — the runtime manifest Mojang's launcher uses (`java-runtime-gamma` = 17, `java-runtime-delta` = 21) | `.zip` |
| Azul | Azul metadata API `https://api.azul.com/metadata/v1/zulu/packages/?java_version=17&os=linux&arch=x86_64&archive_type=tar.gz&latest=true` — the latest GA Zulu build per platform | `.tar.gz` (`.zip` on Windows) |
| Adoptium | `https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture=x64&image_type=jdk&os=linux&vendor=eclipse` — the latest Temurin release per OS/arch | `.tar.gz` / `.zip` |

`size` is the download size in MiB when the catalog provides it, and is
refreshed to the on-disk size after an install.

### 2.4 Rust module — `src/lib/launcher-core/src/java/javamanager.rs` (new)

```rust
pub struct JavaEntry       { pub location: String, pub version: String, pub size_mib: u64 }
pub struct JavaSourceEntry { pub downloadlink: String, pub version: String, pub size_mib: u64 }
pub fn manager_root() -> Result<PathBuf>                 // folamc/JavaManager
pub fn java_dir() -> Result<PathBuf>                     // …/JavaManager/java
pub fn load_downloaded() -> Result<DownloadedJavas>      // missing file → empty
pub fn save_downloaded(&DownloadedJavas) -> Result<()>
pub fn load_sources() -> Result<JavaSources>             // missing → empty
pub fn save_sources(&JavaSources) -> Result<()>
pub fn dir_size_mib(path: &Path) -> u64
pub fn find_java_exe(dir: &Path) -> Option<PathBuf>      // bin/java(.exe) or Contents/Home
pub fn install(provider, version, link, on_progress) -> Result<JavaEntry>  // background executor
pub fn uninstall(provider, version) -> Result<()>
pub async fn refresh_sources(platform) -> Result<JavaSources>            // 3 providers in parallel
```

- `install` downloads to `JavaManager/java/.tmp-<provider>-<version>`
  (streamed, progress callback), extracts (`.zip` via the `zip` crate;
  `.tar.gz` via `flate2` + a minimal tar reader, or `tar` on unix),
  flattens a single nested root dir, renames the temp folder to its final
  name, measures `dir_size_mib`, and writes `downloaded.json`.
- Extraction is **zip-slip safe**: every entry's resolved path must stay
  under the temp dir.
- Archive format is chosen from the `downloadlink` extension plus the
  catalog's archive type.

### 2.5 Settings integration

Settings ▸ Java install (`render_settings_java_install`,
`settings.rs:1611`) gains a **"Managed Javas"** block listing
`downloaded.json` entries (provider, version, size, location, Delete)
and an **"Available from Mojang / Azul / Adoptium"** list from
`javasource.json` with an Install button per entry; "Refresh sources"
re-fetches the catalog. The existing "Detected runtime" probe block
stays above it.

### 2.6 Verification

- `cargo test` launcher-core: round-trip `downloaded.json` and
  `javasource.json` through the structs; `dir_size_mib` on a temp tree;
  `find_java_exe` finds `bin/java.exe` in a fake tree; a zip-slip entry
  is rejected.
- Manual: install one Azul Java from the picker, see it in
  `folamc/JavaManager/java/` and `downloaded.json`, delete it from
  Settings, folder and entry gone.

## 3. Vanilla — "Preparing Minecraft"

### 3.1 Flow

1. The user fills the create dialog (name, icon, loader = Vanilla, game
   version) and presses **Create instance**.
2. The create dialog closes and a **"Preparing Minecraft"** dialog opens
   (`MaterialDialog`, SlideUp). It has no close button while a step
   runs; a "Cancel" text button appears once the first step starts.
3. Three steps, each with a Material 3 Expressive **linear** progress bar
   (the active step's bar runs indeterminate → determinate; finished
   steps show a check and 100%):
   1. **Download the Minecraft `<version>` jar** →
      `launcher/assets/download/com/mojang/minecraft/<version>/minecraft-<version>.jar`
      (existing `downloads::download_client_jar`).
   2. **Download the `<version>.json` index** →
      `launcher/assets/indexes/<version>.json` (new
      `assets::download_index`). Fetches the version JSON's
      `assetIndex.url`, verifies sha1 + size, writes `indexes/<id>.json`.
   3. **Download the assets into objects** →
      `launcher/assets/objects/<2-char prefix>/<hash>` (new
      `assets::download_objects`). Reads the index's `objects` map,
      skips objects already present with the right size, downloads with
      8 parallel workers; progress = objects done / total.
4. When all three finish, the dialog closes and the **Java picker**
   dialog (§5) opens. The instance is created **before** step 1
   (`instances::create_java_instance`), so a failure leaves an instance
   the user can retry from; its `instance.json` carries `prepared: false`
   until the flow completes, then `true`.

### 3.2 New core functions — `launcher-core/src/java/assets.rs` (new)

```rust
pub struct AssetProgress { pub done: u64, pub total: u64, pub bytes: u64, pub bytes_total: u64 }
pub async fn download_index(version: &str, on_progress) -> Result<PathBuf>
pub async fn download_objects(version: &str, on_progress) -> Result<usize>   // count downloaded
pub fn index_path(version: &str) -> Result<PathBuf>      // wraps config::asset_index_path
pub async fn version_json(version: &str) -> Result<Value> // from the cached manifest
pub fn needs_index(version: &str) -> bool
pub fn needs_client_jar(version: &str) -> bool
```

### 3.3 New UI — `src/lib/javaclient/preparing.rs` (new)

A state machine rendered inside a `MaterialDialog`:

```rust
pub(super) struct PreparingState {
    pub title: String,                 // "Preparing Minecraft" / "Preparing Fabric" …
    pub steps: Vec<PreparingStep>,     // label + status + progress
    pub current: usize,
}
pub(super) enum StepStatus { Pending, Running(f32), Done, Failed(String) }
```

Each row is an `m3_type` label + status icon (`check_circle`, `error`, a
spinner) and a `LinearProgress` from `gpui-kit-material` (the M3
Expressive variant with the track gap and indicator animation). On
failure the failed step shows the error inline and the dialog stays open
with **Retry** / **Cancel**.

### 3.4 Verification

- Core tests: `needs_index` / `needs_client_jar` on a temp layout; an
  index sha1 mismatch is rejected.
- Manual: create a Vanilla instance for 26.4.1; the three steps run in
  order with progress; `com/mojang/minecraft/26.4.1/`,
  `indexes/26.4.1.json` and `objects/` are populated; the Java picker
  appears.

## 4. Modded — "Preparing Fabric / NeoForge / Forge / Quilt"

### 4.1 Decision: the Prism-style mapping under `launcher/assets/download/`

The prompt offers two shapes and says "orrr". This plan adopts the
**Prism-style Maven mapping** (the "orrr" paragraph and its table),
because it is what every launcher's `libraries/` directory looks like,
it is already how `config::maven_jar_path` lays files out, and the four
loaders' coordinate sets are public and stable. The literal paths in the
prompt are the simplified form; the table below is the authoritative
layout.

### 4.2 The mapping

| Loader | Primary loader jar (under `launcher/assets/download/`) | Metadata / companions |
| :--- | :--- | :--- |
| Fabric | `net/fabricmc/fabric-loader/<loader_ver>/fabric-loader-<loader_ver>.jar` | `net/fabricmc/intermediary/<mc_ver>/intermediary-<mc_ver>.jar`; core libs `net/fabricmc/sponge-mixin/`, `org/ow2/asm/…` |
| Forge | `net/minecraftforge/forge/<mc_ver>-<forge_ver>/forge-<mc_ver>-<forge_ver>-universal.jar` | patched client `net/minecraft/client/<mc_ver>-<timestamp>/client-<mc_ver>-<timestamp>-srg.jar` (+ `-extra`, `-slim`); `net/minecraftforge/fmlloader/`, `fmlcore/`, `modlauncher/` |
| NeoForge | `net/neoforged/neoforge/<neoforge_ver>/neoforge-<neoforge_ver>-universal.jar` | patched client as Forge; `net/neoforged/fancymodloader/`, `cpw/mods/modlauncher/` |
| Quilt | `org/quiltmc/quilt-loader/<loader_ver>/quilt-loader-<loader_ver>.jar` | `org/quiltmc/hashed/<mc_ver>/hashed-<mc_ver>.jar` (or intermediary); `org/quiltmc/quilt-config/`, `org/ow2/asm/…` |

The loader-jar step also resolves and downloads the companion libraries
listed in the loader's profile JSON (the `libraries` array — the same
shape for all four loaders). Each library has a Maven `name`, a `url`
and a `sha1`; `maven_jar_path` derives the path from the name and the
file is fetched from `url` (Maven Central when absent). The vanilla
index check is step 2, as described below.

### 4.3 Flows

**Preparing Fabric** — steps:

1. **Download the Fabric loader `<ver>` jar** → the §4.2 path.
2. **Check the Minecraft `<mc>` index** — if `indexes/<mc>.json` is
   missing, run Vanilla step 2 (download it) inside this step.
3. **Check the Minecraft `<mc>` jar** — if the client jar is missing,
   run Vanilla step 1 inside it.
4. Vanilla step 3 (assets/objects) is **not** part of the modded flow; it
   runs on the instance's first launch.

**Preparing NeoForge** — same, with a different title and source: the
loader jar comes from `https://maven.neoforged.net/releases`,
coordinates `net.neoforged:neoforge:<ver>`; the version list is the
catalog's `parse_neoforge` list already in `catalog.rs`.

**Preparing Forge** — same; the source is Maven Central
(`net.minecraftforge:forge:<mc_ver>-<forge_ver>`).

**Preparing Quilt** — same as Fabric; the source is
`https://maven.quiltmc.org/repository/release`, coordinates
`org.quiltmc:quilt-loader:<ver>`.

### 4.4 Loader libraries resolution — `launcher-core/src/java/loaders.rs` (new)

```rust
pub enum LoaderKind { Vanilla, Fabric, NeoForge, Forge, Quilt }
pub struct LoaderBuild { pub loader: LoaderKind, pub version: String }
pub fn loader_jar_dest(loader: LoaderKind, version: &str) -> Result<PathBuf>   // §4.2 table
pub async fn install_loader(build: &LoaderBuild, mc_version: &str, on_progress) -> Result<()>
    // 1. fetch the loader profile JSON (per-loader URL, §4.5)
    // 2. download every library (maven path, sha1-verified, skip-if-present)
    // 3. Forge/NeoForge: the processors are deferred (§4.6)
pub async fn install_vanilla_parts(mc_version: &str, on_progress) -> Result<()>   // modded steps 2–3
```

### 4.5 Loader profile sources

| Loader | Version list | Profile / install JSON |
| :--- | :--- | :--- |
| Fabric | `https://meta.fabricmc.net/v2/versions/loader/<mc>` (already cached by the catalog fetch jobs) | same |
| Quilt | `https://meta.quiltmc.org/v3/versions/loader/<mc>` | same |
| NeoForge | `https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml` | `…/neoforge/<ver>/neoforge-<ver>-installer.jar` carries the processor data |
| Forge | `https://files.minecraftforge.net/maven/net/minecraftforge/forge/promotions_slim.json` (already parsed by `parse_forge_metadata`) | `…/forge/<mc_ver>-<forge_ver>/forge-<mc_ver>-<forge_ver>-installer.jar` |

### 4.6 Forge / NeoForge processor step — deferred to launch (honest scope)

Forge and NeoForge need the **installer profile processors** to produce
the patched client (`client-<mc_ver>-<timestamp>-srg.jar`) and the merged
JARs. Running those processors means executing Java tools
(`binarypatcher`, `jarsplitter`, `ForgeAutoRenamingTool`) with the right
arguments — a Java pipeline that belongs to the engine, not the
downloader. This session **downloads everything the processors need**
(installer jar, universal jar, every library, the vanilla client and its
library list) and records `processors_pending: true` in `instance.json`.
Running the processors is scheduled as the first step of the engine's
launch pipeline (§9). The dialog's last step reads "Setup finished — the
engine completes the install on first launch".

This is the honest reading of "use like PrismLauncher does": Prism runs
the processors too, and that piece cannot be done without the engine.

### 4.7 UI

The same `PreparingState` machine (§3.3) with a different title and step
list; the finalize step (the Java picker) is shared with Vanilla (§5).

## 5. Java picker dialog — "Do you want to install Java?"

### 5.1 Behaviour

- Triggered when a "Preparing …" flow completes without a usable Java:
  no detected runtime, or the detected major version is not the one the
  game version wants. The wanted major comes from Mojang's per-version
  `javaVersion.component` (`java-runtime-gamma` = 17 for 1.18–1.20.4,
  `java-runtime-delta` = 21 for 1.20.5+); the catalog already parses
  `javaVersion` per version.
- Title: **"Do you want to install Java?"** Body: "Minecraft <version>
  needs Java <major>." Three provider cards — **Mojang**, **Azul**,
  **Adoptium** — each showing the recommended version for the game
  version (from `javasource.json`; if the catalog has not been fetched
  yet the cards show a spinner and the fetch runs live). Clicking a card
  starts the install with an M3 linear progress; when it is done the
  dialog closes, `downloaded.json` is updated and the instance's
  `java_path` is set to the new Java. **Skip** closes without
  installing.

### 5.2 Where it lives

`src/lib/javaclient/dialogs.rs` — a new `JavaPickerState` in
`JavaDialogs` and `render_java_picker_dialog`, mirroring the existing
`MaterialDialog` usage. Core support: `javamanager::install` (§2.4) and
`catalog::java_major_for_version` (new helper; reads
`javaVersion.majorVersion`).

## 6. The Instances tab — tiles, groups, drag-to-reorder

### 6.1 The tab

A new sidebar entry **Instances** with the folder icon (`"folder"` in the
`javasidemenu` icon table), placed between Home and Discover. It lists
every Java instance as a **tile grid** (a `MaterialCard` with the
instance icon, name, loader + version and a "…" overflow). Tiles are
ordered by `created_at` (newest first) until the user drags them.

### 6.2 Model and persistence — `launcher-core/src/java/layout.rs` (new)

```rust
pub struct InstanceGroup { pub id: String, pub name: String, pub collapsed: bool }
pub struct InstanceLayout {                                      // folamc/launcher/instances-layout.json
    pub groups: Vec<InstanceGroup>,
    pub order: Vec<String>,                   // instance slugs, in display order
    pub group_of: BTreeMap<String, String>,   // slug → group id (absent = no group)
}
```

Stored in `folamc/launcher/instances-layout.json` — outside any instance
folder, so it survives instance deletion and imports. `group_of` keeps
the membership; `order` keeps the tile order inside the whole grid.

### 6.3 Interactions

| Prompt says | Resolution |
| :--- | :--- |
| Hold-and-drag tiles like Windows 8 / 8.1 | Press-and-hold ~250 ms to pick up a tile, then drag; the other tiles shift to make room with an animated slide (spring); on release it snaps to the grid. |
| Drop targets | Drop on a group header → joins that group; drop on the "No group" section → leaves its group. |
| Create group | A button in the tab header; a small dialog asks for the name; the group appears empty with a drop target. |
| Delete group | Right-click the group header → Delete; the group disappears and its tiles fall to "No group" (bottom). The tiles are not deleted, so no confirm step. |
| Collapse / expand | Right-click the header → Collapse / Expand; the header stays, the tiles hide with an M3E size animation; `collapsed` persists. |
| Edit Group List | Right-click any header → Edit Group List: a dialog with the groups as a long banner list (full-width rows); hold and drag a banner to reorder with auto-snap; the tab's group order follows the saved order. |
| Context menu | A Material 3 Expressive context menu (the kit's `MenuPopup`) on right-click — tile: Open, Rename, Delete; group header: Collapse/Expand, Delete group, Edit Group List. On Android the same menu opens from long-press. |
| Click a tile | Opens the instance view (the instance menu — the Home instance card's destination). |

### 6.4 Android

The Android UI (`src/android/apk/java/org/fola/folamc/ui/*`) mirrors the
tab as a list with the same groups. No drag on mobile in this session —
long-press menus only (Move to group, Ungrouped, Collapse).

## 7. Commit sequence

| Sub-commit | Content |
| :--- | :--- |
| **32-1** | Data folder rename `dayz-mc` → `folamc`, `FOLAMC_HOME` alias, one-time migration, docs, tests. |
| **32-2** | Engine-page / shell branding "Dayz" → "FolaMC"; catalog User-Agent. |
| **32-3** | JavaManager core (`javamanager.rs`): layout, `downloaded.json` + `javasource.json`, install/uninstall, zip-slip-safe extraction, tests. |
| **32-4** | Settings ▸ Java install: "Managed Javas" + "Available" lists, Refresh sources, install/delete buttons. |
| **32-5** | Java picker dialog + `java_major_for_version`. |
| **32-6** | Instances tab (folder icon): layout model + `instances-layout.json`, tile grid, context menu, Create group / Delete group / Collapse / Expand. |
| **32-7** | Instances tab: drag-to-reorder with auto-snap; the Edit Group List dialog. |
| **32-8** | "Preparing Minecraft" flow (core `assets.rs` + UI `preparing.rs`). |
| **32-9** | "Preparing Fabric / NeoForge / Forge / Quilt" flows (core `loaders.rs`), the shared finalize step, and the Android Instances list. |

## 8. Verification (end of session)

1. `cargo check` and `cargo test` are clean on the desktop workspace and
   on `src/android/lib/mobile-java` (host).
2. A fresh `FOLAMC_HOME=/tmp/x` start creates the `folamc/` tree and no
   `dayz-mc/`.
3. An existing `dayz-mc/` is migrated with identical contents, and the
   engine page shows "FolaMC" top-left.
4. A Vanilla instance runs the three-step "Preparing Minecraft" with M3
   progress; the files land in §3.1's paths; the Java picker offers
   Mojang / Azul / Adoptium.
5. Fabric / NeoForge / Forge / Quilt: the loader jar and its companions
   land in §4.2's paths; the vanilla index and jar are checked; no
   processors run (the flag is recorded).
6. JavaManager: installing one Azul Java through the picker makes it
   appear in Settings and `downloaded.json`; uninstalling removes it.
7. Instances tab: create a group, drag a tile into it, collapse it,
   delete the group (the tiles fall to "No group"), reorder the groups
   through Edit Group List; after a restart the layout is still in
   `instances-layout.json`.
8. Android: `FOLAMC_TARGETS=3 ./build.sh` produces the signed APK and the
   Instances tab renders the grouped list.

## 9. Follow-ups (not in this session)

- Run the Forge / NeoForge installer processors at first launch (engine).
- Rename the `dayzmc-mobile-java` crate / `.so` (the JNI library name is
  hard-coded in the Java shell).
- Rename the `dayz-horizon-m3` crate / binary (the log filters key on it).
- Mobile drag-to-reorder for the Instances tab.
- Confirm with the user whether `downloaded.json` / `javasource.json`
  sit at the `JavaManager/` root (this plan) or under `html/` (§2.1).
