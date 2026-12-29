# Update UI, Frosty Glass, launch-job motion, accounts, native build, pages, perf

Date: 2026-12-29 · Branch: `main` · Author of every commit: `xREJENx`

Fourteen parts — thirteen of code, one of verification — one commit each,
every commit compilable on its own (`cargo check --workspace --all-targets`
+ the `launcher-core` and `folamc-screens` unit suites). Each part states
what changes, where the motion comes from and how it is checked. What
landed, commit by commit, is under "Results" at the end.

## What came in

- Two videos. Video 6 (12 s): Settings ▸ Appearance ▸ Frosty Glass with its
  sliders (blur radius, strength, tint, grain, corners), switched off and on
  over a light wallpaper. Video 12 (10.5 s): the Launching Horizon dialog →
  "Continue in background" → the top-bar pill ("Launching Horizon · 60%") →
  "Show build" / "Hide build".
- One picture: the Launching Horizon dialog stuck at "Build in the native
  mods — Getting the mod tools for the Dec 28 update: 0 of 198 MB", the Build
  Status panel beside it on the same line.
- The other nine pictures did not arrive (the upload kept one file). Parts
  2, 3, 7, 8 and the Bedrock part design from the written brief and the
  launcher's own Material 3 Expressive system; the assumptions are listed
  under "Assumptions".

## Diagnosis (before any change)

**The frozen "0 of 198 MB" is the helper's own doing.** FolaMC runs Horizon's
`horizon-launcher native-build` with stdout/stderr piped and shows its last
line. The helper's `cli/progress.rs` (`native_progress(tty)`) prints one line
per step, and when its stderr is **not a terminal** it deliberately prints
only the first ("0 of 198 MB") and the last ("198 of 198 MB") line of a
download — nothing in between, and there is no environment switch to force
the detailed mode. So FolaMC cannot show live bytes through a pipe. The fix
is to run the helper on a pseudo-console so it sees a terminal (Part 9).

**The launch wait** is FolaMC's own workspace: every build re-links the
~300 MB engine into the builder's home (`link_dir`, thousands of files), then
deletes it again on drop (`Workspace::clear` → `remove_dir(home/versions)`),
with retries that sleep 200 ms each (Part 10).

**"Offline login was removed"** is the `offline-login` cargo feature: it is
off by default, so standard builds ship without the offline UI. Horizon is
also gated by `require_owner`, which refuses every non-Microsoft account
(Part 6).

## Part 1 — Create instance (Horizon): Minecraft version first, then the build

*Files:* `screens/src/javaclient/rust_create.rs` (+ its tests).*

- `RustCreate.minecraft` starts empty for a new instance; the control shows
  **only** the Minecraft half (`Minecraft <version> ▾`, full width) until a
  version is chosen.
- Picking a Minecraft version sets `minecraft`, narrows the builds, selects
  the newest one and **reveals** the Horizon build half: it grows in from the
  right on `EXPRESSIVE_FAST_SPATIAL` (opacity + 24 px slide + width from 0),
  the divider line draws itself in on the same clock.
- Changing the Minecraft version again re-animates the build half's label
  (the label swaps on a short cross-fade).
- With one Minecraft version the left half stays a plain label but the build
  half still waits for a first choice.
- Editing an existing instance (its Minecraft version is known) starts with
  both halves shown.
- Tests: choosing is required before `creatable()` answers; the build list
  narrows; the reveal state machine (`Awaiting → Chosen`).

## Part 2 — Settings ▸ Update: the update button

*Files:* `screens/src/javaclient/settings.rs` (render_settings_update),
`ui-kit/src/gui/widgets.rs` (new `update_button` widget).*

- "Check for updates" becomes the kit's `update_button`: a filled, pill-shaped
  (28 px) M3E button with a leading `system_update_alt` glyph in a tonal
  circle, the label, and a trailing status chip that says what will happen
  ("Up to date" / "Update available" / "Check"). Its state comes from the
  known latest release.
- Motion: the arrow glyph turns a half round on press (the kit's
  `token_value` on FastSpatial, the same caret motion the update menu uses);
  when a check has run and found something, the trailing chip cross-fades to
  "Update available" and the button's container pulses once on the bouncy
  spring.
- The top bar keeps the animated `version_chip` (unchanged), so the two
  surfaces still agree.

## Part 3 — The update card, Patch Notes as a button, the Notice

*Files:* `screens/src/javaclient/update_popup.rs` (+ tests).*

- Card layout (top to bottom): title row (version · `(verid)` · published
  date), the status chips row, **the Notice** (the release's own notes,
  clamped to three lines, opened in full on click — the reading the card had
  before the buttons arrived), and a footer row with **one button:
  "Patch Notes"** (tonal, leading `description` glyph) at the end.
- The "Notice" text button is gone from the Update menu: the Notice reads on
  the card itself; the Patch Notes button stays because it is how older
  patch notes are read.
- Motion: cards keep their staggered bouncy entrance; the Patch Notes button
  gets a ripple and its glyph does a 12° tilt on hover; the notes slide-over
  keeps its fast-spatial entrance and gains an exit (slides right, fades)
  before the list returns.
- Tests: the card's sections in order; a release without notice text shows
  no notice block; the Patch Notes button opens `NoteKind::PatchNotes`.

## Part 4 — Frosty Glass: the Android 17 look

*Files:* `launcher-core/src/frosty.rs`, `screens/src/javaclient/frosty.rs`,
`screens/src/javaclient/mod.rs` (render), `settings.rs` (page frost).*

What was wrong: the top bar and the rail were each their own 14 px rounded
glass box, the content pane another box with the user's radius, each with
its own rim lines and the same dark tint — three unrelated slabs; the blur
was baked on a 640 px canvas at a quarter of the chosen radius (a faint haze
on a 1300 px window); the tint ignored the theme, so in light mode dark text
sat on a dark veil.

- **Shape**: one shape grammar. The chrome (top bar + rail) is frosted as one
  full-height glass that follows the **window's** corners (no inner rounding
  on the bar, no box around the rail). The content pane is the single
  floating glass card: inset by 8 px from the chrome and the window edge,
  rounded with the user's corner radius (28 px default, clamped 12–64).
- **Blur**: the bake canvas follows the window's aspect (1280 px wide), the
  Gaussian sigma is `radius × 0.5` at that scale, so "80 px" really reads as
  80 px on screen; strength stays a cross-fade toward the sharp wallpaper.
- **Tint**: theme-aware. Dark theme: the user's tint as chosen. Light theme:
  the same hue lifted toward white (85 % toward the theme surface) so text
  keeps its contrast. The rims flip with the theme (white specular in dark,
  dark edge in light).
- **Cards on glass**: inside the frosted pane the surface roles turn
  translucent through the material `Scope` (SURFACE 0.42, containers 0.55),
  so cards sit on the glass instead of being opaque patches.
- Motion: turning Frosty Glass on fades the panes in on FastEffects; moving a
  slider re-bakes off the UI thread (as before) and cross-fades the new bake
  over the old (220 ms) instead of cutting.
- Tests (`launcher-core`): the light-theme tint is lighter than the dark
  one; the sigma scales with the canvas; the existing frost tests still pass.

## Part 5 — "Continue in background" morphs the dialog into the pill

*Files:* `screens/src/javaclient/rust_job_dialog.rs`,
`background_progress.rs`, `rust_job.rs` (state), `mod.rs` (render order).*

- New job-dialog phase: `Open → Sinking → Background → Rising → Open`.
- **Sinking** (Continue in background): the dialog unmounts at once; a
  ghost of its surface (bounds recorded at paint time) travels to the pill's
  bounds (also recorded) on `EXPRESSIVE_DEFAULT_SPATIAL`: position, size and
  corner radius interpolate (28 px → 18 px), the headline shrinks with the
  box, opacity holds until the last 25 %. The scrim fades on FastEffects.
  When the ghost lands the pill **gulps**: its padding overshoots once on the
  bouncy spring, and the download glyph swaps in with a 180° turn.
- **Rising** (click the pill): the ghost leaves the pill and grows back to
  the dialog's bounds; the real dialog mounts when the ghost is at 85 % and
  takes over (cross-fade, no flash).
- **Show build / Hide build**: the Build Status panel pushes in from the
  right (48 px slide + opacity + its own width growing on FastSpatial) and
  the Status Menu is pushed left by the same amount; hiding reverses it. The
  panel no longer appears in one frame.
- The pill's own progress line keeps running; it is now the same element the
  ghost lands on (ids shared).
- Tests: the phase machine (every transition and its reverse; cancel while
  sinking; a finished job while in Background); the interpolated rect at
  t = 0 and t = 1 equals the endpoints.

## Part 6 — Offline login in the account dropdown; Ely.By and offline can get Horizon

*Files:* `Cargo.toml` (feature default), `screens/src/javaclient/mod.rs`
(top-bar menu), `dialogs.rs`, `launcher-core/src/rust/launch.rs`,
`screens/src/javaclient/rust_play.rs`, `rust_packs.rs`, `Docs/routing`.*

- `offline-login` becomes a default feature of the launcher, the screens and
  launcher-core, so the offline profile is back in every build.
- The top-bar account dropdown gains **"Offline login"** (`cloud_off` glyph,
  supporting text "Play with a player name, without signing in") between
  "Add new account" and "Update profile"; it opens the account manager's
  offline form. It is not on the main menu.
- Horizon no longer requires a Microsoft account: `require_owner` becomes
  `require_account` — any signed-in account (Microsoft, Ely.By, offline) may
  download and play; `prepare` and the modpack route use it; the error text
  says "Add an account in Settings ▸ Account".
- The offline profile form in the account manager no longer locks behind a
  Microsoft account ("Sign in with a Microsoft or Ely.By account first" is
  gone).
- Motion: the new menu item enters with the menu's existing stagger.
- Tests: `require_account` accepts `legacy` and offline accounts and refuses
  an empty username; the feature compiles on and off.

## Part 7 — The tab cards' size (every tab)

*Files:* `screens/src/javaclient/details.rs`, `rust_details.rs`,
`skins.rs`, `gallery.rs`, `servers.rs` (the tab content host).*

- The content card of every details tab is sized by the host, not by each
  tab: a `tab_card` helper (`ui-kit/src/gui/widgets.rs`) gives the same
  width (the pane's full width minus 24 px gutters), the same 16 px inner
  padding, the same 20 px radius and the same minimum height to Mods,
  Screenshots, Resourcepacks, Shaderpacks, World, Console, Skins and Gallery.
- Rows inside the card take the card's width (`w_full`), so a short row no
  longer leaves a half-width card; long rows wrap instead of overflowing.
- Motion: the card's height animates between tabs on FastSpatial when the
  content height differs.
- Tests: the helper's computed width at three pane widths.

## Part 8 — Bedrock server version

*Files:* `launcher-core/src/server/sources.rs`, `catalog.rs`,
`screens/src/javaclient/servers.rs` (+ tests).*

- Bedrock gets a live source: Mojang's Bedrock dedicated-server download
  page is not an API, so the version list comes from the FolaAssets
  `index.json` (as before) **sorted as Bedrock versions** (`1.21.80` sorts
  after `1.21.7`; the old Java sort put `1.21.7` above `1.21.80`), and the
  wizard shows `Bedrock <version>` with the build's own version label
  instead of the Minecraft-Java label.
- A Bedrock host's overview shows the version it was created with.
- Tests: Bedrock version ordering; the label format.

## Part 9 — Native build: live progress on a pseudo-console

*Files:* `launcher-core/src/rust/native/process.rs`, new `native/pty.rs`,
new `native/ansi.rs`, `Cargo.toml` of launcher-core (`windows-sys` /
`libc`, both already in the lock), `screens/src/javaclient/rust_play.rs`,
`rust_job.rs`.*

- `process::run` starts the helper on a pseudo-console: ConPTY on Windows
  (`CreatePseudoConsole` + `STARTUPINFOEX`, 4096 columns so nothing wraps),
  `openpty` + `setsid` on Unix; stdin is closed right away. If the pseudo
  console cannot be made, it falls back to today's pipes.
- `ansi.rs` strips CSI/OSC sequences and treats a lone `\r` as "replace the
  current line" (cargo's download bar), so the helper's lines arrive clean.
- `NativeProgress` gains `Bytes { label, done, total }`, parsed from
  "Getting the mod tools for X: 12 of 198 MB" and "Downloading Rust …: 37 %";
  the dialog's row shows a real determinate bar with the byte counts, and
  the Build Status line updates per megabyte.
- The step → row mapping stays; the pill's percent now moves during the
  toolchain download instead of sitting at 0.
- Tests: the ANSI stripper (CSI, OSC, lone CR, split escape at a chunk
  boundary); the byte parser; the fallback path.

## Part 10 — Native build launch speed

*Files:* `launcher-core/src/rust/native/workspace.rs`, `native.rs`,
`screens/src/javaclient/rust_play.rs`.*

- The engine handed to the builder is **kept** between builds: `home/
  versions/<version>` is linked once and reused while the engine's files are
  unchanged (a stamp with the engine's `.installed` time and file count);
  only `versions/native-*` builds are cleared.
- `Workspace::clear` no longer retries ten times with 200 ms sleeps when the
  folder is already gone; removal happens once after the build and once at
  the next prepare.
- The mod check (`sha256` per mod) and the engine link run in parallel on a
  background thread while the dialog is already up, so the first line of
  output appears within a second.
- A reused finished build (`reusable`) skips the workspace entirely (as
  today), and `worlds::guard` runs on the UI thread's job thread without
  re-hashing.
- Test: the stamp decides reuse vs relink.

## Part 11 — Own pages, not overlays

*Files:* `screens/src/javaclient/mod.rs` (render), `update_popup.rs`,
`settings.rs`, `shell.rs`.*

- The Update menu becomes a **page**: opening it unmounts the launcher chrome
  (the Settings rule), it gets the Settings-style back arrow and its own
  entrance (the page slides in from the right on the emphasized spatial
  token, the list's cards stagger behind it). The notes slide-over stays
  inside the page.
- The Discover mod page becomes a page the same way (the launcher page
  beneath is destroyed while it is open, so nothing behind it can be clicked
  or scrolled — the bug class the Settings page already fixed).
- Closing either page plays the reverse (slide out to the right, then the
  chrome remounts and the tab's entrance plays).
- Tests: the page flags and their transitions.

## Part 12 — Compile time

*Files:* `Cargo.toml`.*

- `[profile.dev]`: `debug = "line-tables-only"` (panics still carry file and
  line; DWARF type info is what made the check slow), `codegen-units = 256`
  for the dev profile; `[profile.dev.package."*"]` `opt-level = 0` except the
  proc-macros and build scripts (`opt-level = 1`) which run at compile time.
- `[profile.test]` shares the dev settings.
- Measured: a clean `cargo check --workspace` and a warm re-check before and
  after (the numbers go in the commit message).

## Part 13 — FPS

*Files:* `screens/src/javaclient/mod.rs`, `rust_job_dialog.rs`,
`background_progress.rs`, `home_bg.rs`, `settings.rs`, `tick_rust_job`.*

- The job's progress is **shared** (`Arc<Mutex<JobProgress>>`) instead of
  cloned every frame: the top-bar pill and the dialog read a snapshot of the
  scalars (step, fraction, message head) and the Build Status log keeps a
  ring of lines that is re-rendered only when `line_count` moved.
- `background_status()` no longer clones the 300-line ring per frame; the
  pill reads `step` and `fraction` through a `JobLink::summary()` that
  copies three small values.
- The Home and Instances backgrounds animate at 60 fps only while visible
  (as today) but the shape field is drawn to a cached layer when the pointer
  is idle (one `paint_image` per frame instead of the whole path field).
- The frost pane's tint layer is merged into the image paint (one quad
  instead of two).
- `render_topbar`'s account menu items are built once per open instead of
  per frame.
- Tests: the summary struct; the ring's "moved" check.

## Part 14 — Final verification and docs

- `cargo check --workspace --all-targets`, `cargo test -p launcher-core
  --lib`, `cargo test -p folamc-screens --lib` and `cargo check --target
  x86_64-pc-windows-msvc -p launcher-core` (the Windows branches type-check).
- `Docs/routing/STARTUP_FLOW.md` updated for offline login; the plan file
  gets the verification results.

## Assumptions (the pictures that did not arrive)

- Part 2: the "design like Image 2" is taken as the launcher's own filled
  tonal-pill language (the "Import from launcher" / "Play" buttons).
- Part 3: "the card in the red box" is taken as the bottom-end of the
  release card.
- Part 7: "the card in every tab" is taken as the content card of the
  instance details tabs.
- Part 8: "show version correctly" is taken as wrong ordering/labels of
  Bedrock versions in the create-server wizard.
- If any of these miss the mark, the part's file list above says exactly
  where to redirect.

## Results (2026-12-30)

Every commit is authored as `xREJENx` and pushed to `main`; each one
compiles and its suites pass on its own.

| Part | Commit | What landed |
| --- | --- | --- |
| 1 | `d9259ea4` | Create instance (Horizon): the Minecraft version is chosen first; the Horizon build appears after it and grows in. |
| 2 | `0d9a3b29` | Settings ▸ Update: the update button is a filled pill with a tonal state badge (Check / Up to date / Update available) whose glyph turns, and a status chip that fades in. |
| 3 | `9b6afec5` | Update card: the Notice reads on the card (three lines, click opens the notes at it), one Patch Notes button at the card's end; the "Notice" text button is gone; the notes slide-over leaves with motion. |
| 4 | `9d6b0579` | Frosty Glass: one window-wide glass under the chrome and one floating content card; the blur is baked at the window's scale (1280 px wide, sigma = radius / 2); the tint follows the theme (the light theme lifts it toward white). |
| 5 | `212fa653` | "Continue in background": the popup sinks into the top-bar pill as a ghost between the two, a click raises it back; Build Status pushes in and out; the pill gulps once when the popup lands. |
| 6 | `efd0b886` (+ `2be9216a`, `ed6293cc`, `4ff77ad6`) | "Offline login" is back in the account dropdown; `offline-login` is a default feature; Ely.By and offline accounts download and play Horizon (only an empty account is refused). |
| 7 | `dcc722d4` | Every tab's content sits in one card of one size (`tab_card`: 16 px padding, at least 220 px tall, 20 px corners). |
| 8 | `9ab2f39a` | Bedrock's version is labelled "Bedrock version" and ordered by its own numbers. |
| 9 | `0ea7f8fe` | The native builder runs on a pseudo-console (ConPTY on Windows, `openpty` on Unix), so its download progress is live ("99 of 198 MB", percent); its output arrives as clean lines (ANSI and carriage returns removed). |
| 10 | `e7080888` | The engine's link is kept between builds; a launch no longer waits for the re-link (and the ~300 MB copy). |
| 11 | `e2f4fcb9` | `PageMotion` and `page.rs`: the Settings page, the Update page and a Discover project's page are pages of their own — the launcher beneath unmounts, they slide in from the right and back out; the kit's lists remember where they were left. |
| 12 | `a28ce6ac` | Dev builds keep line numbers but not DWARF type information: a clean workspace check takes 145 s instead of 165 s, and 1.2 GB instead of 1.7 GB. |
| 13 | `de04f8f3` | A slow clock (120 ms) looks at work that runs without frames; a job in the pill and a running game no longer keep the launcher at 60 fps; the console is drawn again only when a line arrived; the Build Status panel lays out the newest 100 lines. |
| 14 | this section, `ea76b429` | Verification below; one stale installer test fixed. |

### Where the work differs from the plan above

- **Part 8 (Bedrock):** no version list can be shown yet. Nothing
  publishes one: Bedrock has no version API, and `server/bedrock/index.json`
  is a 404 on FolaAssets (Release) and FolaAssets-BETA. The wizard now names
  and orders Bedrock versions correctly and says why it has none; publishing
  that `index.json` (the same format as the other software) turns the list on
  with no code change.
- **Part 11:** the plan named a slide-out and a stagger; what landed is one
  page type (`PageMotion`) shared by three pages, with the back arrow's press
  feedback and the Frosty Glass rule of the Settings page. The lists' scroll
  place is kept across the unmount (new, found while testing the pages).
- **Part 12:** only the debug-information knobs were changed, because they
  were the ones measured (`codegen-units` and per-package `opt-level` were not).
- **Part 13:** the plan's cached Home/Instances background layers, the merged
  tint quad and the cached account-menu items were not done. The Home and
  Instances backgrounds already animate only while their tab is visible, and
  the frost is a baked image (Part 4), so the measured win came from
  elsewhere: the slow clock, the console's line count and the job's summary.
- **Part 2, 3, 7:** designed from the written brief (their pictures did not
  arrive); see "Assumptions".

### Verification

- `cargo check --workspace --all-targets`: clean. Three warnings remain, all
  older than this plan and all in the CLI crate (`src/cli/shared.rs`: unused
  `engine_file`, unused `dir`; `src/version.rs`: `track_label` and
  `display_version` never used).
- `cargo test --workspace --no-fail-fast`, after `ea76b429`: all green —
  `dayz-horizon-m3` 16, `folamc-installer` 9, `folamc-screens` 159 (2
  ignored), `folamc-ui-kit` 32, `folamc-updater` 5, `launcher-core` 260 (7
  ignored) and its 14 integration suites (114 tests). Before `ea76b429` one
  installer test failed on `main` (it expected 0.1.0 from a 0.1.1 fixture).
- Part 9's Windows branches (`pty.rs`, `process.rs`) were type-checked for
  `x86_64-pc-windows-msvc` in an isolated crate with only `windows-sys`: the
  whole of `launcher-core` cannot be checked for Windows here, because
  `ring`'s build script needs a Windows compiler. The pseudo-console was
  exercised end to end on Linux (a real builder run, live "N of M MB").
- The launcher itself was not run with a display in this sandbox: the
  screens are covered by their draw tests (the view is drawn without a
  window), not by eye.

