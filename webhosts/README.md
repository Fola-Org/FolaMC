# webhosts — the FolaMC web face

This folder is the launcher's website, served by **GitHub Pages** at
<https://fola-org.github.io/FolaMC/>.

> **This folder is permanent.** It is the site's source and stays on the repo
> forever — do not delete or move it. The Pages workflow
> (`.github/workflows/webhosts-pages.yml`) publishes this folder on every push
> to `main`; the site is never served from a clone elsewhere.

## What's inside

| Path | What it is |
| --- | --- |
| `index.html` | Landing page — hero, the three launcher features, latest release, theme teaser |
| `launcher.html` | The interactive launcher: Login → Select Mode → the client (Home, Instances, Discover, Skins, Gallery, Servers, Settings) |
| `downloads.html` | Release (FolaAssets) & Beta (FolaAssets-BETA) channels with real per-platform artifacts |
| `patchnotes.html` | The current version's patch notes (`patches.md`) |
| `themes.html` | The four web themes + the dynamic seed playground |
| `404.html` | Not-found page |
| `DESIGN.md` | The design document — read this before changing anything visual |
| `css/m3-tokens.css` | M3 type / shape / motion / spacing tokens |
| `css/themes.css` | The 4 M3 colour schemes (light + dark), generated |
| `css/app.css` | M3 components & layouts |
| `js/theme.js` | Theme engine (palette, mode, contrast, persistence) |
| `js/mcu.bundle.js` | Vendored Material Color Utilities (Apache-2.0) for dynamic colour |
| `js/data.js` | Launcher demo data |
| `js/app.js` | The launcher demo app |
| `js/themes-data.js` | Generated theme metadata for the themes page |
| `assets/` | Self-hosted fonts (OFL), logo & favicons, gallery art, sample skins |

No build step, no CDN: the site is fully self-contained static HTML/CSS/JS.

## Editing rules

1. **Design before make** — changes to tokens, themes or screens start as a
   change to `DESIGN.md`.
2. `css/themes.css` and `js/themes-data.js` are generated (see the header of
   each file) — don't hand-edit the colour values.
3. Everything the browser loads must live under `webhosts/` — no external
   URLs, the site stays self-contained.
