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
| **Rust Mode** | Switch the launcher between Java and Rust. Rust mode plays Horizon, with its mods, shaders and modpacks. Native mods and Sunrise are coming later. |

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
