# FolaMC Updater

The desktop **update helper** for FolaMC — `updater.exe` on Windows,
`updater` on Linux/macOS. The launcher writes an `update.info` hand-off
file next to this binary and starts it right before quitting; the updater
then shows a small progress dialog, downloads the target release and
replaces the running install in place.

```
cargo run -p folamc-updater                # from the repository root
cargo build --release -p folamc-updater
```

## The hand-off file (`update.info`)

Plain text, written by the launcher, read by the updater:

```text
# UPDATE INFO
CURR_VERSION_ID = 1        <- src/version.rs VERID of the running build
CURR_VERSION = 0.1.0       <- src/version.rs version of the running build
INSTALLED_DATE = 23/12/2026

# UPGRADE INFO
UPDATE_VERSION_ID = 2      <- the index track number to update to
UPDATE_VERSION = 0.1.1     <- its VERSION_STR
```

## What the dialog shows

```
Updating — Beta
0.1.1 -> 0.1.2
Beta channel — github.com/Fola-Org/FolaAssets-BETA
─────────────────────────────  %  (byte / target byte)
```

- "Updating" (or "Updating — Beta" on the Beta channel) with the
  `(your version) -> (target version)` line under it.
- The source line — which channel this is and the repo it is read from
  (Release → `Fola-Org/FolaAssets`, Beta → `Fola-Org/FolaAssets-BETA`) —
  slides in under the version line when the dialog opens.
- FolaMC's own M3E **wavy progressbar** (the same `m3e_linear_indicator`
  the launcher and installer use), which starts waving at 5% progress.
- The `percent% (byte / target byte)` counters under the bar.

## What it does

1. Reads `update.info` from its own folder (the install folder).
2. Fetches the releases of the hand-off's channel repo — `FolaAssets` on
   Release, `FolaAssets-BETA` on Beta, **full releases only** (a draft or a
   pre-release is never an update) — and resolves the release whose tag
   number is the target verid, then this platform's asset from that
   release (`folamc-<platform>.<ext>`, by download URL).
3. Downloads it with live byte progress.
4. Replaces the install:
   - **Windows** — what the installer's Update function does: remove all
     files in the install folder, unpack the new `.zip` (folamc.exe + its
     .dlls + the new updater), remove the `.zip`.
   - **Linux** — deletes the bin and replaces it with the new one from
     the `.zip` (plus the new updater when the archive carries it).
   - **macOS** — a `.dmg` artifact is mounted, its contents are copied
     over the install, and the image is detached; `.zip` follows the
     Linux path.
5. Restarts FolaMC and exits.

## Files

| Path | What it is |
| --- | --- |
| `src/main.rs` | The progress dialog window + boot |
| `src/pipeline.rs` | Resolve → download → replace pipeline |
| `src/assets.rs` | Embedded Roboto faces + the asset source |
