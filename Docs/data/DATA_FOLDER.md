# Data Folder — `folamc`

All persistent launcher data lives in a single cross-platform folder.

## Platform paths

| OS | Path |
| :--- | :--- |
| Windows | `%APPDATA%\folamc\` |
| Linux | `$XDG_DATA_HOME/folamc/` (fallback `~/.local/share/folamc/`) |
| macOS | `~/Library/Application Support/folamc/` |
| Android | `/storage/emulated/0/FolaMCData/` (public shared storage — see below) |

Override with `FOLAMC_HOME=/custom/path` (or the legacy `DAYZ_MC_HOME`,
both accepted, `FOLAMC_HOME` wins) if needed (for testing).

## Android: the public `FolaMCData` root

The Android app pins its data root to **`/storage/emulated/0/FolaMCData`**
— deliberately OUTSIDE `Android/data` and outside the app-private
partition, so users can drop mods, resource packs, shader packs and
worlds into their instances with any file manager (scoped storage
forbids that inside `Android/data`). Access is the proven
model: All-files-access (`MANAGE_EXTERNAL_STORAGE`) on Android 11+,
legacy storage + runtime `WRITE_EXTERNAL_STORAGE` on Android 10 and
below. A gate screen resolves the grant before `Launcher.init` pins the
root (one root per process); a declined grant falls back to the
app's own external files dir with a notice, and a later grant migrates
the tree into the public folder on the next start (sources are kept as
backup, never deleted).

The folder was named `folamcdata` through 0.1.0_05; the rename to
`FolaMCData` migrates an old folder's content in on the next start
(sources kept as backup). On a case-insensitive emulated volume both
names resolve to the same folder, so the migration is a no-op there.

## Directory tree

```
folamc/
├── launcher.conf
├── settings.json
├── skins/
│   ├── index.json
│   └── <id>.png
├── Users/
│   ├── login_session.json
│   └── stored_session.json
└── launcher/
    └── server/                      — the hosting panel (see below)
        ├── hosts/<server-name>/     — one folder per hosted server
        └── html/                    — version indexes + the SHARED engine store
```

The whole tree is created automatically at startup by `data::ensure_initialized()`.

## `launcher/assets/`

Minecraft files shared by all instances.

```
launcher/assets/
├── indexes/<id>.json          Asset index, named by its id (`36` for 26.4.1)
├── objects/                   Asset objects, named by hash
├── versions/<version>.json    Mojang version JSON
├── natives/                   Per-OS native jars
│   └── LWJGL/<version>/
└── download/                  Library, loader and client jars, Maven-style
    └── LWJGL/<version>/       e.g. LWJGL/3.3.3/lwjgl-3.3.3.jar
```

`<version>` is the version of the LWJGL file itself, so one Minecraft
version can use two folders (`3.4.3-mojang` and `3.4.3-mojang-2.15.0`).
A launch only gets the LWJGL files its Minecraft version names.

Up to 0.1.1 the index was saved as `indexes/<version>.json` and LWJGL under
`org/lwjgl/`. Files there are checked and copied to the new place when a
version is prepared or launched. The old ones are not deleted.

## `launcher/rust/`

Everything of Rust mode. It never shares instances with `launcher/java/`.

```
launcher/rust/
├── instances/                       Rust instances
│   └── [<group>/]<instance>/
│       ├── instance.json            `engine` is `rust`, `loader_version` the engine version
│       └── minecraft/               The game folder: saves, mods, options, logs
├── html/horizon/                    Horizon's mod index
│   ├── download/<engine version>/   A downloaded engine, e.g. nightly-2026-12-25-0342a42
│   └── staging/                     Modpacks while they are being installed
├── prepared/
│   ├── engine/<version>/            Game files prepared for the engine
│   └── native/<name>/               Games built with native mods
└── builder/                         Horizon's native mod builder
    ├── launcher/<version>/          The builder's program
    ├── home/                        Its toolchain and caches
    ├── work/                        The mods of the build that runs
    └── build.log                    The last build
```

`prepared/engine/<version>/` is `<minecraft>-s<schema>-o<output version>`, for
example `26.4.1-s7-o31`. Every engine and instance that agrees on those three
shares the folder. A build that finds the shared one incomplete gets its own,
with `-<engine version>` at the end.

`prepared/native/<name>/` is `<engine version>-<16 hex digits>`; the digits
stand for the mods in the build.

Folders that start with a dot are unfinished or being removed:
`.tmp-<id>` (a download), `.<version>.partial` (a preparation that goes on
where it stopped) and `.<name>.removed`.

Settings ▸ Rust engine shows the sizes and removes engines, prepared files,
native builds and the builder. Its clean-up only removes prepared files that
no instance or installed engine needs, and native builds for engine versions
that no instance plays.

### Android: the engine is an app in the launcher's private storage

Android runs no program that was downloaded, so on Android the Horizon
engine is not `horizon-client` and `horizon-prepare` but an app the launcher
installs, and a build is the app's APK. Android also refuses to install an
app from public shared storage (or from any folder another app can write
to), so the engine is never kept under `FolaMCData`: it lives in the
launcher's own storage, outside the tree above.

```
<private home>/engine/horizon/
└── <engine version>/                 e.g. nightly-2026-12-25-0342a42
    ├── horizon-android-arm64.apk       The engine app, checked against the signed SHA256SUMS
    └── research-lock.json              The Minecraft version the build plays
```

`<private home>` is `FOLAMC_PRIVATE_HOME` (the Android app sets it to its
`getFilesDir()`); without it the data folder is used, which is what the
tests do. The builds are listed from `Fola-Org/horizon-android` (Horizon's
own repository everywhere else) under the same nightly names, and are
checked the same way (`SHA256SUMS` signed for the channel and for the
version); `FOLAMC_HORIZON_EXTRA_KEY` can name one more release key for a
build Fola-Org signs with its own key. Settings ▸ Rust engine shows and
removes these builds like the desktop's.

## `launcher.conf`

INI-style flat file that controls startup routing.

```ini
#Launcher Config

LOGINSCREEN_SKIPPED="0"
ENGINEPAGE_SELECTED="0"

#End Launcher Config
```

| Key | Values | Behavior |
| :--- | :--- | :--- |
| `LOGINSCREEN_SKIPPED` | `"0"` / `"1"` | `"0"` → show Login screen. `"1"` → skip Login. |
| `ENGINEPAGE_SELECTED` | `"0"` / `"1"` | `"0"` → show Engine Select. `"1"` → skip Engine Select. |

Parser ignores `#` comments and blank lines, and strips surrounding quotes. Writer preserves the `#Launcher Config` / `#End Launcher Config` frame.

## `Users/login_session.json`

Saved account credentials grouped by provider (`user_microsoft`, `user_offline`, `user_elyby`), keyed by username.

```json
{
  "login_session": {
    "user_microsoft": {
      "Player": {
        "Token": "mc_access_token",
        "Session": "ms_refresh_token",
        "UUID": "uuid"
      }
    },
    "user_offline": {},
    "user_elyby": {}
  }
}
```

## `Users/stored_session.json`

The currently active session.

```json
{
  "sessionid": {
    "loggedin": {
      "Username": "Player",
      "Session": "mc_access_token",
      "UUID": "uuid",
      "COOKIE": "ms_refresh_token"
    }
  }
}
```

`COOKIE` is persisted so authenticated CLI commands can read it without re-authenticating.

## `skins/`

The skins created in the Skins tab. Each PNG is a copy of the picked file; `index.json` lists them with their name and arm model.

```json
[{ "id": "uuid", "name": "Knight", "slim": false }]
```

## `settings.json`

Non-routing user settings (engine choice, version, game args, auto-update). `horizon` holds how Horizon games start: `custom_window_size`, `window_width`, `window_height` and `fullscreen`. Loaded/saved via `data::load_settings()` / `data::save_settings()`.

## `launcher/server/`

The Server tab's hosting panel. A hosted server owns ONE folder under
`hosts/`; the server ENGINE is never copied into it — every host
launches the shared engine by relative path, the same disk economy the
Java manager plays with runtimes.

```
launcher/server/
├── hosts/<server-name>/
│   ├── folamc-server.json           — the host manifest (software, versions, the wizard's answers)
│   ├── server.properties            — generated: motd, level-seed, gamemode, difficulty,
│   │                                  hardcore, white-list (join policy), online-mode (offline accounts);
│   │                                  PumpkinMC gets pumpkin.toml, SteelMC config/*.toml instead
│   ├── eula.txt                     — eula=true (written only after the EULA checkbox)
│   ├── world/                       — New World: empty · Existing World: the picked folder copied in
│   ├── logs/                        — created on first run
│   ├── start.sh                     — launches the SHARED engine (java -jar for Java engines)
│   └── start.bat                    — the Windows twin
├── html/<software>/index.json       — the per-software version index, cached 24 h
└── html/download/<software>/<version>/   — the SHARED engine store: downloaded ONCE
    ├── <the engine jar or binary>
    └── folamc-software.json         — sha256 + size + source url + fetched-at
```

- The index source order: a cache younger than 24 h, then the software's
  own live source (the table in `launcher-core/src/server/sources.rs`),
  then the channel's asset repo (`Fola-Org/FolaAssets` on Release,
  `Fola-Org/FolaAssets-BETA` on Beta) at `server/<software>/index.json`,
  then the stale cache.
- Forge, NeoForge and Quilt share only their installer: it runs once in
  the new host folder and leaves its libraries there. Its output is in
  `logs/installer.log`.
- Bedrock, Horizon Server and Sunrise Server are listed but cannot be
  created yet.
- Deleting a host removes only its `hosts/<name>/` folder — other hosts
  may share the same engine build in `html/download/`.
- Rust-based engines (Pumpkin, Steel, Horizon, Sunrise) use the exact
  same host layout and menus; `start.sh` execs the binary instead of
  `java -jar`.
