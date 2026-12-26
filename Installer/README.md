# FolaMC Installer

The desktop **installer launcher** for FolaMC — a Rust wizard built with the
launcher's own Material UI 3 stack (`gpui-kit` + `gpui-kit-material` +
`folamc-ui-kit`), so it looks and moves like the launcher itself.

```
cargo run -p folamc-installer          # from the repository root
cargo build --release -p folamc-installer
```

## What it does

- **400x600 window, locked** — not user-resizable; the size cannot change.
- **Palette from the desktop wallpaper** — the same dynamic-color pipeline
  the launcher's Appearance settings use: the wallpaper is reduced to one
  seed (launcher-core's `palette` scoring; Windows reads
  `HKCU\Control Panel\Desktop → WallPaper`) and the Material scheme is
  generated from it, falling back to Fola pink.
- **Page 1 — Welcome.** Banner (1024x512 PNG at 400x200) and the greeting;
  nav is Cancel + Next.
- **Page 2 — Choose type to install.** Complete / Portable radios, each
  with its own path input + Browse (native folder picker), plus Reinstall
  when a FolaMC was detected (installer manifest or the launcher's data
  folder).
- **Page 3 — Choose Version.** Latest / Custom / Update (Update appears
  only when a FolaMC is installed). Custom opens a whole-screen picker
  with Date | Version | Size | (select) rows read from the channel's own
  release page — `Fola-Org/FolaAssets` on Release, `Fola-Org/FolaAssets-BETA`
  on Beta, **full releases only** in both (a pre-release or a draft is never
  offered; the tag number — `r3`, `b4` — is the version id; parsed by
  launcher-core's updater parser). The Release / Beta chips name the repo
  they read, and a "Source: github.com/…" line slides in under them on every
  switch; while the page is being read, the wavy M3E bar runs over
  "Loading … versions from …".
- **Page 4 — Progress.** Download (name + size in bytes) then Installing
  (name + percent), each with FolaMC's own M3E Loading Circle and the wavy
  Progressbar (which starts waving at 5% progress, per the launcher's spec
  sheet). Auto-advances when both phases succeed. `.zip` artifacts extract
  into the install folder; `.msi`/`.dmg` are placed for their native
  installers. Failures show a Retry card.
- **Page 5 — Final.** Thank-you line, the Launch FolaMC checkbox, and a
  Done-only nav bar.

Every page enters on the M3 Expressive **bouncy** spring
(`EXPRESSIVE_BOUNCY_SPATIAL`), and the buttons are the kit's
`MaterialButton` with the pressed-shape morph + pointer ripple.

## Files of interest

| Path | What it is |
| --- | --- |
| `src/installer.rs` | The wizard shell: pages, nav bar, shared state |
| `src/pages/` | One module per page |
| `src/releases.rs` | The channel's release page (versions, dates, sizes) |
| `src/install.rs` | Download + place + manifest pipeline |
| `src/detect.rs` | Installed-FolaMC detection + the install manifest |
| `src/launch.rs` | Finding and starting the installed launcher |
| `src/theme.rs` | Wallpaper → seed → Material dynamic scheme |
| `assets/banner_*.png` | The four page banners (1024x512) |
