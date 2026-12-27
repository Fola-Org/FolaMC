<div align="center">

<img width="640" alt="Fola Banner" src="https://github.com/Fola-Org/FolaMC/blob/main/assets/fola_pink_nobg.png?raw=true" />

# FolaMC

**A modern, high-performance Rust and Java Minecraft Launcher crafted with Material You (Material UI 3) design.**

[![GitHub Stars](https://img.shields.io/github/stars/Fola-Org/FolaMC?style=for-the-badge&logo=github&color=0B4F8A)](https://github.com/Fola-Org/FolaMC/stargazers)
[![GitHub Forks](https://img.shields.io/github/forks/Fola-Org/FolaMC?style=for-the-badge&logo=github&color=1565C0)](https://github.com/Fola-Org/FolaMC/network/members)
[![GitHub Issues](https://img.shields.io/github/issues/Fola-Org/FolaMC?style=for-the-badge&logo=github&color=1976D2)](https://github.com/Fola-Org/FolaMC/issues)
[![License](https://img.shields.io/github/license/Fola-Org/FolaMC?style=for-the-badge&color=2196F3)](https://github.com/Fola-Org/FolaMC/blob/main/LICENSE)
[![Discord](https://img.shields.io/discord/1501674362150060204?style=for-the-badge&logo=discord&logoColor=white&label=Join%20Discord&color=5865F2)](https://discord.gg/VKNT9GPxPr)

[Report Bug](https://github.com/Fola-Org/FolaMC/issues) · [Request Feature](https://github.com/Fola-Org/FolaMC/issues) · [Join Community](https://discord.gg/VKNT9GPxPr)

</div>

---

## Features

| Feature | Description |
| :--- | :--- |
| **Material UI 3 Design** | Clean, adaptive, and responsive interface following Material You guidelines. |
| **Java Edition First** | Instances, loaders, Modrinth + CurseForge discovery, skins and accounts for Minecraft: Java Edition. |
<<<<<<< HEAD
| **Rust Mode Ready** | Switch the launcher between Java and Rust/Horizon. Rust mode uses Horizon's own release builds (`horizon-client` and `horizon-prepare`). |
=======
| **Rust Mode** | Switch the launcher between Java and Rust. Rust mode plays Horizon, with its mods, shaders and modpacks. Native mods and Sunrise are coming later. |
>>>>>>> a45a1c234d355555330ae17dac6362a8b0110d44

---

## Community & Support

Have questions, want to share feedback, or looking to follow development updates? Join our official Discord server!

<div align="center">

[![Join FolaMC Discord](https://discord.com/api/guilds/1501674362150060204/widget.png?style=banner2)](https://discord.gg/VKNT9GPxPr)

</div>

---

## Getting Started

**Everything compiles locally from source — there is no CI and no prebuilt
artifacts.** You run the builds yourself.

### Prerequisites
* **Rust** (latest stable toolchain via `rustup`)
* **Java Development Kit (JDK)** 17 or 21 (for running modern Minecraft versions)
* **Git**

### Build — the easy way

Pick your targets with one of the build scripts (they all share the same
picker):

```
Build for (0 Windows, 1 Linux, 2 MacOS, 3 Android)
> 0 1 3
```

Separate numbers with spaces — e.g. `0 1 3` builds Windows + Linux + Android
and skips 2 (macOS).

| Script | Host |
| :--- | :--- |
| `./build.sh`    | Linux / macOS / WSL (bash) |
| `build.bat`     | Windows (wraps `build.ps1`) |
| `./build.ps1`   | any host with PowerShell |

Outputs land in `Build/` (outside `src/`):

```none
Build/
├── windows/bin/folamc.exe
├── linux/bin/folamc            # the binary
├── linux/bin/FolaMC-<arch>.AppImage
├── macos/bin/folamc
├── android/FolaMC-<version>-<abi>.apk   # the installer (org.fola.folamc)
└── android/<abi>/libdayzmc_mobile_java.{a,so,rlib}
```

Non-interactive (same picker, pre-answered):

```bash
FOLAMC_TARGETS="0 1 3" ./build.sh
```

### Build — by hand

```bash
# 1. Clone the repository
git clone https://github.com/Fola-Org/FolaMC.git
cd FolaMC

# 2. Build and run the desktop launcher (from the repository root)
cargo run --release
```

## Command-line interface (CLI)

The same executable that opens the graphical launcher also exposes its
functionality on the command line. Run it with no arguments to open the GUI;
any arguments dispatch to the CLI before tracing or the GUI start, so terminal
output stays clean.

Two equivalent syntax styles normalize to the same command:

```bash
# Positional style
folamc executables <java|rust> <command> [args...]

# Flag style
folamc --<java|rust> --<command> [args...]
```

`--json` is a global switch for machine-readable output (where supported).
Status and progress always go to stderr; results go to stdout.

```bash
folamc --help                 # both engines, syntaxes and examples
folamc --java --help          # Java engine commands
folamc --rust --help          # Rust/Horizon engine commands
folamc --version
```

### Examples

```bash
folamc executables java show-instances
folamc executables rust show-instances
folamc --java --show-instances
folamc --rust --show-instances
folamc --java --prepare
folamc --java --play
folamc --java --skin --upload path/to/skin.png
folamc --rust --update
folamc --java --settings language=en accent-color=blue
```

### Java engine commands

| Command | What it does |
| :--- | :--- |
| `show-instances` | List `launcher/java/instances` entries (newest first). |
| `install <version\|latest> [--loader <vanilla\|fabric\|forge\|neoforge\|quilt>] [--loader-version <v>] [--name <name>] [--group <group>] [--no-prepare]` | Create a Java instance and prepare it (unless `--no-prepare`). `latest` resolves the newest stable Minecraft release. |
| `prepare [--instance <slug\|name>]` | Prepare all instances, or one instance: client jar, libraries, assets and the mod loader. |
| `play [--instance <slug\|name>] [--offline] [--offline-name <name>] [--width <n>] [--height <n>]` | Launch the newest (or named) prepared instance. Online launches refresh the active Microsoft session; offline launches use the active non-Microsoft account, or an offline profile in `offline-login` builds. |
| `update [--beta] [--download] [--install]` | Check FolaMC's update channel; `--download` saves the installer and `--install` runs it. |
| `server [list\|create <name>\|start <name>\|delete <name>]` | Manage dedicated Java server hosts (`vanilla`, `paper`, `purpur`, `pufferfish`, `leaf`, `folia`, `forge`, `neoforge`, `fabric`, `quilt`, `arclight`, `mohist`). `create` accepts `--software`, `--mc-version`, `--loader-version`, `--motd`, `--seed`, `--gamemode`, `--difficulty`, `--join`, `--world`, `--offline-accounts`, and requires `--accept-eula`. |

### Rust engine commands (Horizon)

Horizon is a separate project; its release archive supplies the
`horizon-client` and `horizon-prepare` binaries. FolaMC downloads releases from
`horizon-rust/horizon`, verifies `SHA256SUMS` when published, and keeps every
unpacked build in its own folder.

| Command | What it does |
| :--- | :--- |
| `show-instances` | List `launcher/rust/instances` entries plus the active Horizon build and whether resources are prepared. |
| `install <latest\|nightly\|nightly-YYYY-MM-DD> [--name <name>] [--no-instance]` | Download this platform's Horizon archive, verify its SHA-256 against `SHA256SUMS`, unpack it under `launcher/rust/horizon/<build>/`, activate it, and create a Horizon instance. `latest`/`nightly` follow the rolling nightly release. |
| `prepare [--instance <slug\|name>] [--server-jar <path>] [--java-home <dir>] [--minecraft-dir <dir>] [--force] [--version-json <path>] [--client-jar <path>] [--libraries-dir <dir>] [--assets-dir <dir>]` | Run `horizon-prepare --check`; if resources are missing or `--force` is set, ensure the pinned Minecraft files and server jar, then run `horizon-prepare --prepare --complete --progress json` into `launcher/rust/resources`. |
| `play [--instance <slug\|name>] [--fullscreen] [--width <n>] [--height <n>] [--player-dir <dir>] [--quick-play-singleplayer <world>] [--quick-play-multiplayer <host[:port]>] [--developer-single-player]` | Launch Horizon via `horizon-client` with prepared resources. Requires a Microsoft account session (passed as JSON on stdin with `--session-stdin`); `--developer-single-player` runs account-free single-player. Horizon's documented exit codes (`0`, `1`, `2`, `75`, `101`) and crash-report path are reported. |
| `update` | Check the newest Horizon nightly. When a newer build exists, unpack it into a new build folder, keep the old one, activate the new build and mark instances for re-preparation. |
| `server [list\|create <name>\|start <name>\|delete <name>]` | Manage dedicated Rust server hosts (`pumpkin`, `steel`). `create` accepts the same options as Java mode; `steel` has no whitelist, so it needs `--join everyone`. |

### Shared commands

These work in either mode; the selected mode chooses which instances and logs
are used.

| Command | What it does |
| :--- | :--- |
| `account [list\|sign-in\|sign-out\|switch <name>\|offline <name>]` | List accounts, run Microsoft device-code sign-in, clear the active session, switch to a saved account, or create/activate an offline profile (`offline-login` builds). |
| `settings [key=value ...]` | With no arguments, print every setting as `key=value`. Otherwise apply one or more changes. Unknown keys and unknown fields in `settings.json` are preserved; aliases such as `language=en` and `accent-color=blue` are persisted alongside the typed settings. |
| `skin [show\|--upload <file.png> [--slim] [--save] [--name <name>]\|--cape <id\|none\|list>]` | Show the active account's current skin, upload a 64x64/64x32 PNG, or list/set/clear the account's Mojang cape. `--save` also adds the uploaded skin to the local library. |
| `logs [--instance <slug\|name>] [--server <name>] [--lines <n>] [--crash]` | Print the latest game or server log (default: last 200 lines), or the newest crash report. |
| `share-log [--instance <slug\|name>] [--server <name>] [--lines <n>]` | Upload the latest log to mclo.gs after scrubbing private data (paths, usernames, tokens, UUIDs) and print its URL and delete token. |

### Data layout and environment

Under the FolaMC data folder (`FOLAMC_HOME` / `DAYZ_MC_HOME` override it):

```text
launcher/java/instances/<slug>/     Java instances (instance.json, minecraft/)
launcher/rust/instances/<slug>/     Horizon instances (game dir and home)
launcher/rust/horizon/<build>/      Unpacked Horizon builds (old builds kept)
launcher/rust/resources/            Prepared Horizon resources
launcher/assets/                    Shared Minecraft assets, libraries, versions
launcher/server/                    Dedicated server hosts and shared engine store
```

| Variable | Purpose |
| :--- | :--- |
| `FOLAMC_HOME` / `DAYZ_MC_HOME` | Override the launcher data folder. |
| `FOLAMC_HORIZON_BUILD` | Folder holding `horizon-client` and `horizon-prepare` (overrides managed builds). |
| `HORIZON_CLIENT` / `HORIZON_PREPARE` | Explicit paths to the Horizon binaries. |
| `FOLAMC_PASTE_URL` | Override the mclo.gs upload endpoint (used by tests/proxies). |

Exit codes: `0` success/help/version, `1` runtime failure (printed as
`error: ...` on stderr), `2` command-line/usage error.

### Build the Android target (the .apk installer)

`FOLAMC_TARGETS=3 ./build.sh` packs a **signed, installable APK** —
`Build/android/FolaMC-<version>-arm64.apk`, installer location
`org.fola.folamc` — built from this repository's own app shell
([`src/android/apk`](src/android/README.md)) plus the
`dayzmc-mobile-java` engine library:

```bash
FOLAMC_TARGETS=3 ./build.sh
# -> Build/android/FolaMC-0.1.0-arm64.apk   (adb install -r …)

# More ABIs in one APK:
FOLAMC_ANDROID_ABIS="aarch64-linux-android armv7-linux-androideabi" ./build.sh
# -> Build/android/FolaMC-0.1.0-universal.apk

# The old Rust-only library flow (for CI — no APK, no SDK needed):
FOLAMC_ANDROID_LIB_ONLY=1 FOLAMC_TARGETS=3 ./build.sh
# -> Build/android/<abi>/libdayzmc_mobile_java.{a,rlib}
```

On the first Android build the script bootstraps what a bare machine is
missing — a JDK, the SDK build-tools + platform jar and an NDK — into
`Build/.cache/` (one-time, ~2 GB; an existing `ANDROID_HOME` or
`FOLAMC_ANDROID_SDK` is reused as-is). The APK is signed with a generated
sideload keystore (`Build/.cache/folamc-debug.keystore`, alias and
password `folamc`) — fine for `adb install` and manual sharing; ship a
store release through your own keystore.

The build script **verifies** that each rustup target is installed (and
installs a missing one in the open, printing
`rustup target add aarch64-linux-android` if it ever fails) — a silently
skipped install is what produced the old
`error[E0463]: can't find crate for std`.

The APK **is** the full launcher. The Android UI — framework-only Java,
no Gradle/AndroidX — re-houses the desktop launcher: splash, the
Microsoft login, engine select, Home / Discover / Skins / Gallery /
Servers, the Settings page and the dialogs. It is driven by the same
`launcher-core` Rust logic the desktop uses (settings.json, the account
store, instances, the catalog, the auth flows), compiled into
`libdayzmc_mobile_java.so` and served over the `Launcher` JNI bridge,
and it sizes itself to the device — bottom navigation on phones, the
navigation rail + two-pane Settings on tablets. See
[`src/android/README.md`](src/android/README.md) for the app map and the
JNI surface.

---

## Discord Rich Presence

The launcher can show what you are doing on your Discord profile (current
screen, elapsed time and a button to the FolaMC Discord). It is controlled by
**Settings ▸ Advanced features ▸ Discord Rich Presence** (on by default) and
needs the Discord **desktop** app running.

It works out of the box using FolaMC's built-in Discord application, which
supplies the "Playing …" title. The card's large logo is
`assets/drp_logo.png`, loaded by Discord's media proxy from its public GitHub
raw URL (`LARGE_IMAGE_URL` in `src/launcher/discord.rs`), so that file must
stay committed and pushed on `main`. No portal setup is required.

Advanced users can point the card at their own Discord application instead
by entering its **Application ID** under **Settings ▸ Advanced features ▸
Custom Discord application ID** (or launching with
`FOLAMC_DISCORD_CLIENT_ID=<id>`). Create one at
<https://discord.com/developers/applications>; the card then shows under that
application's name (the logo URL is unaffected). Leaving the field empty
keeps the built-in application.

Developers can also change the baked-in default `DEFAULT_CLIENT_ID` in
[`src/launcher/discord.rs`](src/launcher/discord.rs).

---

## Repository layout

```none
FolaMC/
├── build.sh / build.bat / build.ps1   # interactive target picker (0-3)
├── Cargo.toml / Cargo.lock            # the desktop launcher crate
├── src/
│   ├── main.rs / app.rs               # entry + application shell
│   ├── launcher/                      # logic parts (auth, versions, config, …)
│   ├── ui/                            # window shell (root view)
│   ├── lib/                           # shared components, each in its own folder
│   │   ├── gui/                       # the canonical widget library: design
│   │   │                              # tokens + one anatomy per visual pattern
│   │   ├── loginscreen/  modeselect/  javaclient/  javasidemenu/
│   │   ├── m3pill/  splitpill/  assets/
│   │   └── …
│   └── android/
│       ├── apk/                       # the installer shell: manifest
│       │                              # (org.fola.folamc), res, Engine+Activity
│       └── lib/mobile-java/           # the launcher's Android runtime library
├── Build/                             # build-script output (gitignored)
├── Docs/                              # internal reference docs
├── dplan/                             # implementation plan records
├── assets/                            # banner and README images
├── LICENSE
└── README.md
```

This repository is the launcher only — the Rust engine ships as a separate
project. The Android UI port of this launcher lives in the
[Astral-Ports](https://github.com/Fola-Org/Astral-Ports) repository.

---

## Star History

If you enjoy using **FolaMC**, please consider giving the repository a star to support the project!

<div align="center">

<a href="https://star-history.com/#Fola-Org/FolaMC&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Fola-Org/FolaMC&type=Date&theme=dark" />
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=Fola-Org/FolaMC&type=Date" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=Fola-Org/FolaMC&type=Date" width="600" />
  </picture>
</a>

</div>

---

## License

Distributed under the **GNU General Public License v3.0**. See [`LICENSE`](https://github.com/Fola-Org/FolaMC/blob/main/LICENSE) information.
