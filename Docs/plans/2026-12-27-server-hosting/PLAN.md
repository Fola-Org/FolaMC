# Server Hosting — the Server tab becomes a local hosting panel

**Date:** 2026-12-27 · **Status:** in progress · **Owner:** xREJENx

The Server tab stops being a "saved multiplayer servers" placeholder and
becomes a **local server hosting panel**: the user creates Minecraft
servers in a wizard, the launcher stores each server's own files under one
host folder, and every server **engine jar is downloaded once and shared**
by every host that runs the same software + version — the same trick the
Java manager plays with runtimes. The user spends disk on worlds, not on
five copies of the same Paper jar.

## 1. The data contract

Everything lives under the launcher data root (`folamc/launcher/…`):

```
folamc/launcher/server/
├── hosts/
│   └── <server-name>/                  — one folder per hosted server
│       ├── folamc-server.json          — the host manifest (software, versions, wizard answers)
│       ├── server.properties           — generated vanilla-format properties
│       ├── eula.txt                    — eula=true (only written after the EULA checkbox)
│       ├── world/                      — New World: empty; Existing World: copied in
│       ├── start.sh                    — launches the SHARED jar by relative path
│       ├── start.bat                   — the Windows twin
│       └── logs/                       — created on first run
├── html/
│   └── <software>/index.json           — the per-software version index (fetched, cached 24 h)
└── html/download/
    └── <software>/<version>/           — the SHARED store: downloaded once
        ├── <the jar or binary>
        └── folamc-software.json        — sha256 + size + source url + fetched-at
```

- `hosts/` holds only what is uniquely the server's (world, properties,
  logs). The engine is **never copied** into a host: `start.sh` points at
  `../../html/download/<software>/<version>/<jar>` by relative path, so a
  hundred Paper 1.21.4 hosts share one 60 MB jar.
- `html/<software>/index.json` is the fetch data (the folder is named
  `html` per the launcher's existing `html` cache convention). The
  source order is: the software's OWN live API where one is verified
  (Vanilla → piston-meta, PaperMC → fill v3, Purpur → the Purpur API,
  Fabric → fabric meta), then the running channel's asset repo
  (`Fola-Org/FolaAssets` on Release, `Fola-Org/FolaAssets-BETA` on Beta),
  then the stale cache. A live answer is re-cached in the same place; a
  software with no verified direct source (Bedrock, the plugin families
  beyond Paper/Purpur, the hybrids, the Rust engines) waits for its
  asset-repo index — the wizard names that honestly.
- Deleting a host never touches `html/download` — other hosts may share it.

## 2. The software catalogue (20 entries, 6 categories)

| Category | Software (slug) |
| --- | --- |
| Official | Minecraft Vanilla (`vanilla`), Minecraft Bedrock (`bedrock`) |
| Plugin Server | CraftBukkit (`craftbukkit`), Spigot (`spigot`) |
| Optimized Plugin Server | PaperMC (`paper`), Purpur (`purpur`), Pufferfish (`pufferfish`), Leaf (`leaf`), Folia (`folia`) |
| Modded Server | Forge (`forge`), NeoForge (`neoforge`), Fabric (`fabric`), Quilt (`quilt`) |
| Hybrid Server | Arclight (`arclight`), Mohist (`mohist`), CardBoard (`cardboard`) |
| Rust Based | PumpkinMC (`pumpkin`), SteelMC (`steelmc`), Horizon Server (`horizon`), Sunrise Server (`sunrise`) |

- **Version selects:** every software shows a Minecraft version picker.
  Modded + Hybrid software additionally show a **modloader version**
  picker (their own build version, paired with the MC version in the
  index). Official and Optimized Plugin software show the Minecraft
  picker only — there is no modloader to pick.
- **Hardcore gating:** the Hardcore difficulty only appears for
  Java-edition software lines on Minecraft versions that support it
  (1.0+); Bedrock and the Rust-based engines never offer Hardcore.
- **Rust-based servers** use the exact same menus as Java ones — the host
  manifest carries the software, and every menu is software-agnostic.

## 3. The create wizard (same shell as Create Instance)

Page 1 — **Software Select**
- Category chips (Official / Plugin Server / Optimized Plugin Server /
  Modded Server / Hybrid Server / Rust Based), then the software cards of
  the picked category.
- Minecraft version dropdown (from the launcher's loaded version list);
  modloader version dropdown only while a Modded/Hybrid software is picked.
- Continue → page 2.

Page 2 — **Setup**
- Server Detail: Server name (required, folder-safe, unique), Message of
  the day.
- World: New World | Existing World (existing → pick a world folder, it
  is copied into the host).
- Seed: free text → `level-seed` (empty = random).
- Game Mode: Survival | Creative | Adventure.
- Difficulty: Peaceful | Easy | Hard | Hardcore (Hardcore gated per §2).
- Who can join: Friend only | Everyone with the address
  (`white-list=true` vs `false`).
- Optional: Allow offline accounts (`online-mode=false`).
- License: "I agree to the Minecraft EULA" — a link plus a checkbox; the
  Create button stays disabled until it is ticked and the name is valid.
- **Create Server** → the creation flow.

## 4. The creation flow (animated)

1. The wizard closes into a progress sheet: "Downloading Paper 1.21.4…"
   with the launcher's wavy progress bar.
2. The shared store downloads the engine ONCE (sha-verified, atomic
   rename); a host that reuses an existing jar skips straight ahead.
3. The host folder is written (properties, eula, world, start scripts).
4. A toast lands ("Server created — Paper 1.21.4"), the Server tab list
   refreshes with its entrance animation.

## 5. The Server tab

- Same page anatomy as Home/Instances: headline + support line, then the
  content. Empty state: a centered "Create server" hero card. With hosts:
  server cards (name, software chip, version, MOTD, join policy, status
  dot), with the Instances-style stagger entrance.
- The rail stays the launcher's shared side menu; the Server tab is its
  last destination (`servers`).

## 6. The hosting menu (server detail)

Opening a server card opens a detail view with a **hosting-style
navigation bar** — Overview / Console / Files / Settings — themed exactly
like the Instance details menu (same rail look, same page transitions):

- **Overview:** the host's facts (software, versions, MOTD, world, join
  policy, folder path) + Start / Stop.
- **Console:** the live server process output (the launcher spawns the
  shared jar with the Java manager's runtime and tails stdout/stderr) and
  a command line, like `whitelist add <player>`. Stop sends `stop`, so
  the world is saved.
- **Files:** the host folder's file list + "Open folder".
- **Settings:** the mutable properties (MOTD, join policy, offline
  accounts) with a Save that updates those keys in the engine's own
  settings file and keeps every other key.

## 7. Parts (each its own commit, each compilable + tested)

| # | Part | Commit |
| --- | --- | --- |
| 1 | This plan | `Server: the plan — a hosting tab, a shared software store, a two-page create wizard` |
| 2 | Core model: software table, categories, `ServerHost`, paths, serde | `Server: the model — 20 software entries, 6 categories, the host manifest, serde + tests` |
| 3 | Catalogue: per-software `index.json` fetch, cache, parse | `Server: the catalogue — each software's version index, fetched from the channel's asset repo and cached` |
| 4 | Shared store: download-once, sha-verify, reuse, size | `Server: the shared store — one download per software+version, shared by every host` |
| 5 | Host create / list / delete: properties, eula, world, start scripts | `Server: the host — create writes properties, eula, world and start scripts; list and delete` |
| 6 | The Server tab + the whole create wizard (both pages) | `Server: the tab and the create wizard — the hosting panel's pages` |
| 7 | Creation flow: the background download + the wavy progress sheet | `Server: the creation flow — the animated download-to-hosted pipeline` |
| 8 | Hosting menu: Overview / Console / Files / Settings + Start/Stop | `Server: the hosting menu — a hosting navigation bar in the Instance menu's theme, with a live console` |
| 9 | Docs (DATA_FOLDER.md) + the full check | `Server: the docs — the server data folder contract` |

## 8. Animation requirements (MUST)

- Tab entrance: the launcher's expressive content progress + card
  stagger (the Instances page's exact mount shape).
- Wizard page change: shared-axis slide between page 1 and page 2.
- Creation: the wavy progress bar while the shared store downloads.
- Server cards and the hosting nav play the same spring tokens as the
  Instance tiles and details nav — no hard cuts anywhere.

## 9. The live catalogues (the follow-up)

These answer directly (`sources.rs`):

| Software | Live index | Engine |
| --- | --- | --- |
| Minecraft Vanilla | piston-meta manifest v2 (releases) | the per-version JSON's `downloads.server` |
| PaperMC, Folia | fill.papermc.io v3 project | the per-version latest build (URL + sha256) |
| Purpur | api.purpurmc.org v2 project | `builds.latest` → the `/download` URL |
| Pufferfish | ci.pufferfish.host jobs | the job's last successful artifact |
| Leaf, Arclight, PumpkinMC, SteelMC | GitHub releases | the release asset (+ sha256 digest) |
| Mohist | api.mohistmc.com | the picked build (+ sha256) |
| Fabric | meta.fabricmc.net game + loader lists | `loader/{mc}/{loader}/{installer}/server/jar` |
| Forge, NeoForge | their maven version lists | the installer, run once in the host folder |
| Quilt | meta.quiltmc.org game + loader lists | the installer, run once in the host folder |

SteelMC is offered from Minecraft 26.3 on: its older releases take
commands only from a real terminal, so they could not be stopped cleanly.

Not available yet, and shown that way in the wizard: Bedrock (an archive
with its own settings format), CraftBukkit and Spigot (built locally with
BuildTools), CardBoard (a mod on a Fabric server), Horizon Server and
Sunrise Server (prepared game files).

The UI follow-ups (this part): the wizard's category badge is the
Instance menu's connected segmented strip (picture 2), the dialog body
and the Server/hosting pages wear the launcher's real rails (nothing
flush against an edge), the source hint names the truth per software,
and the console's tailed lines land timestamped like the user's log
(`[HH:MM:SS] [SERVER] : message`).
