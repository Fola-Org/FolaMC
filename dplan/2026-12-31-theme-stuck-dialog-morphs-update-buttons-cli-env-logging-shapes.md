# Theme stuck, dialog morphs, update buttons, CLI flags, env names, logging, shapes

Date: 2026-12-31 · Branch: `main` · Author of every commit: `xREJENx`

Fourteen parts — twelve of code, the patch notes, and one of verification —
one commit each, every commit compilable on its own (`cargo check
--workspace --locked --all-targets` plus the `launcher-core` and
`folamc-screens` unit suites). Each part states what changes, where the
motion comes from and how it is checked. What landed, commit by commit, is
under "Results" at the end.

## What came in

- Video 1 (35.6 s): Settings ▸ Appearance, the "Theme palette" row. The
  owner clicks swatch after swatch — teal, M3 Default, purple, red, olive,
  red — then keeps clicking while the page stays red. The selection ring
  moves to the purple and the green swatch; the card, the slider, the
  sidebar highlight and the buttons stay red. The launcher is closed and
  started again and comes up green: the last click was saved, the paint
  never followed. The second half drags in the custom colour pad and clicks
  "A palette" back and forth; the theme lags behind the pointer.
- Video 2 (4.1 s): Create instance → the Icon editor opens over it, the
  owner picks a colour, presses the editor's Cancel — the editor fades out
  and the Create instance dialog fades in, in place. No window moves.
- Video 3 (15.4 s): Create instance → "Choose a destination" → Cancel →
  Create instance, three times; each step is a swap, nothing morphs. Then
  "Preparing Horizon" → "Download in background": the dialog sinks into the
  top-bar pill and the pill's download icon spins once. Clicking the pill
  brings the dialog back at the top-right, away from the pill, in one frame.
- One picture arrived (the Home tab). The three the brief numbers 2, 3 and
  4 did not: the server creation page, the update menu and the animation
  shapes are designed from the written brief and the launcher's own code;
  the assumptions are listed under "Assumptions".

## Diagnosis (before any change)

**The stuck theme is one scheduling defect.** `step_theme`
(`settings.rs:222-227`) calls the kit's `advance_component_theme` and, while
it reports a transition running, schedules itself again with
`window.on_next_frame`. Every call starts such a frame chain, and the chains
never end. The kit holds one thread-local paint whose `advance` resets its
own clock every time the target differs from the last one it was given
(`from = current; started = now`). Two live chains therefore undo each
other every frame — chain A retargets to red, chain B retargets to purple,
each reset leaves the blend at its start — and both keep reporting
`running`. The page freezes on the colour it had at the second click while
`settings.json` holds the last one. Every later click adds another immortal
chain, which is also the lag. The custom colour pad starts one chain per
dragged point, so it freezes from the second point on.

**The flicks are unmounts.** The Create instance dialog is FolaMC's own
layer (`dialog_layer_with`, `preparing.rs:2207`): it plays a 150 ms fade and
a 300 ms rise when it mounts and nothing when it unmounts. The destination
picker and the Icon editor are kit modals that slide up over it. Going
Create instance → Choose a destination unmounts the first in the same
frame; Cancel remounts it and replays the rise. The Icon editor's window
bounds never move — only the kit's scrim and slide play.

**The pill's dialog lands in the wrong place.** The rise out of the pill
(`rising_surface`, `rust_job_dialog.rs:196-252`) is placed with
`.absolute().left(x).top(y)` inside the layer's centred surface wrapper,
whose only child is absolute — so the wrapper lays out as a 0×0 box in the
middle of the viewport and the reveal lands at viewport-centre + (x, y).
When the spring settles the centred layer takes over and the dialog jumps.
The spin is one line: `role_icon("download", …).rotate(gulp * PI)`
(`background_progress.rs:165-166`).

**The server wizard has no scroll.** `render_server_wizard`
(`servers.rs:638`) wraps its body in `dialog_content` only. The Create
instance dialog had the same fault and was given a scroll cap
(`dialogs.rs:1834-1848`); the wizard's own comment says it uses "the same
Material shell as Create instance" but omits that wrapper, so on a short or
zoomed window the bottom of the card — the EULA checkbox that gates the
Create button — is clipped.

**"Notice" shows the release body.** In the update popup, "Notice" is not
a button: it is the clickable preview of the GitHub release's `body`
(`update_popup.rs:1189-1210`), which today is mostly the Build workflow's
placeholder text. The owner wants it to show the repository's `NOTICE`.

**Logging goes nowhere.** `main.rs:122-135` builds one fmt layer with no
writer, so a GUI launch loses every line; the filter `warn,dayz_horizon_m3=
info` names the binary crate only, so the 142 INFO/DEBUG events in
`launcher_core` and `folamc_screens` are dropped by default.

**The CLI has no short flags.** `Args::parse` (`shared.rs:87-89`) rejects
every `-x`. Help is hand-written separately from the per-command allow-lists
and the two already disagree (`--world`, `--crash`, the rust prepare layout
flags are accepted and undocumented).

**The shapes are hard-coded.** `home_bg.rs:15-16` paints the eleven
background shapes from a fixed Microsoft-purple `PALETTE`; no theme role is
read, so the field never matches a palette the owner picks.

## Assumptions

1. Picture 2 ("the card doesn't fix yet on server creation page") is the
   clipped wizard card — the only layout fault found on that page. Part 3
   fixes the clip and lets the software cards shrink.
2. Picture 3 (patch note and notice buttons "as static button") means two
   fixed buttons in the update popup's action bar, on every page.
3. "Patch note for user downloaded version" means the version the user is
   running (the build's own version), not the newest card.
4. Picture 4 (animation shape colour) is the Home/Instances background
   field; its colours become theme roles.
5. "Download in background … sucked in the download icon" is kept; only the
   icon's spin is removed, and the pill's tap becomes a suck-out.
6. Env renames cover code, build scripts and living docs. The dated files
   under `dplan/` are records of their day and are left as written. The
   crate name `dayz-horizon-m3` is not an env variable and stays.

## Part 1 — Theme: one driver for the palette transition

*Files:* `src/lib/screens/src/javaclient/settings.rs` (+ its tests).*

- `step_theme` becomes a tiny driver: a latest-target slot and one pending
  flag. A call stores its scheme; if no frame chain is pending it advances
  at once (event context, as the kit requires) and starts the one chain;
  if a chain is pending it only stores the target.
- The chain re-reads the latest target every frame and ends when the kit
  reports the transition settled. A mid-flight click retargets the blend
  once, from the colour on screen, which is the kit's intended path.
- The driver is generic over its advance function, so it is unit-tested
  against a fake kit that reproduces the retarget semantics: two chains
  freeze (the old behaviour, asserted as the reason), the driver arrives at
  the latest target with exactly one scheduled frame per tick.
- A headless view test in `rust_view_tests.rs` clicks swatch A, advances
  the clock, clicks B, advances past the transition and asserts
  `theme::scheme()` is B's scheme.

## Part 2 — Theme: the colour pad applies every point, once per frame

*Files:* `settings.rs` (+ tests).*

- `set_background_color` builds a `SeedScheme` for every drag point; the
  pointer can deliver several per frame. The pad and hue handlers now store
  the latest HSV and mark the colour dirty; one build per frame happens in
  the same driver's frame callback, then steps the theme.
- The hex field, "Surprise me" and the saved-palette click go through the
  same call (single events, unchanged behaviour).
- Unit test: N stored points in one frame produce exactly one scheme build.

## Part 3 — Create server: the card fits its window

*Files:* `src/lib/screens/src/javaclient/servers.rs`.*

- The wizard body is wrapped in the Create instance dialog's scroll cap
  (`max_h = viewport − 300`, floor 320 px, `overflow_y_scroll`), so the
  card never runs past the window and the EULA checkbox is reachable.
- The software cards stop reserving the check mark's 40 px when they are
  not selected, and may shrink (`min_w_0`, a minimum width, a truncating
  label) instead of pushing the row wider than the dialog.
- Checked with `cargo check`; a view test asserts the body's height stays
  under the cap on a short window when the harness allows it.

## Part 4 — One morph primitive for every dialog travel

*Files:* `preparing.rs`, `rust_job_dialog.rs`, `rust_view_tests.rs`.*

- The bounds math of `rising_surface` moves into
  `reveal_between(from, to, u, viewport, radius, content)`: an absolute box
  whose left/top/width/height/corner are `a + (b − a) · u`, clipped, around
  content laid out once at its final size and offset by `−(x, y)`; content
  opacity follows `u`.
- `dialog_layer_with` places its surface wrapper at `inset_0` while a
  travel runs, so absolute children resolve against the whole window — the
  fix for the pill's dialog landing at viewport-centre + offset.
- `rising_surface` becomes a caller of `reveal_between`; the existing view
  test keeps passing and gains an assertion on the reveal's origin.

## Part 5 — Icon editor: pops out of the icon, shrinks back into it

*Files:* `dialogs.rs`, `mod.rs`, `preparing.rs`.*

- The Create instance dialog records the big icon preview's bounds and the
  editor records its own (the pill's canvas pattern).
- Opening (Customize, or a click on the big preview) sets a bouncy
  `M3Motion` toward 1 and mounts the editor through `dialog_layer_with`
  with `reveal_between(icon preview, editor, u)`: the window grows out of
  the icon.
- Cancel, Save and the close icon target 0; the editor stays mounted until
  the spring settles, shrinking into the icon preview's rect, then
  unmounts. Nothing fades in place any more.
- The editor keeps its surface styling (headline, close icon, body); the
  kit's `SlideUp` modal animation is dropped from it.

## Part 6 — Create instance ↔ Choose a destination: one window, two shapes

*Files:* `modpack_groupselect.rs`, `dialogs.rs`, `mod.rs`.*

- The Create instance dialog stays mounted while the destination picker is
  open or travelling; its own surface fades with the travel instead of
  unmounting.
- The picker gets a bouncy `M3Motion` and renders through
  `reveal_between(create dialog bounds, picker bounds, u)`; pressing Create
  instance grows the one window into the picker, Cancel shrinks it back.
- The scrim stays; a scrim click still cancels unless a job is being
  created; Escape is unchanged.

## Part 7 — Preparing dialog: no spin, a suck-out with bounce

*Files:* `background_progress.rs`, `mod.rs`, `rust_job_dialog.rs`,
`rust_play.rs`, `rust_view_tests.rs`.*

- The download icon's `.rotate(gulp)` and the gulp plumbing
  (`pill_gulp_ms`, its frame requests and its test) are removed: the sink
  into the pill stays, the icon stays still.
- With Part 4's placement fix, tapping the pill grows the dialog out of the
  pill's rect on the existing bouncy spring and it settles in place — no
  jump, no flick. The dialog's resting bounds are recorded only while the
  job is `Open`, so a mid-flight frame cannot overwrite them.
- View test: the reveal's origin lies on the line between the pill's and
  the dialog's origins.

## Part 8 — Update menu: Patch Notes and Notice as fixed buttons

*Files:* `update_popup.rs`, `update.rs` (+ tests), `patches.md`,
`.github/workflows/build.yml` (one comment).*

- The action bar (Back · Refresh · Update) gains two fixed text buttons,
  **Patch Notes** and **Notice**, on every page but the download.
- **Patch Notes** shows the running version's notes: the release whose id
  equals the build's `verid()` when it is listed, else the channel's asset
  URL for that id; when that cannot be fetched, the `patches.md` compiled
  into the build. Per-card Patch Notes stay for other versions.
- **Notice** fetches `https://raw.githubusercontent.com/Fola-Org/FolaMC/
  main/NOTICE` and shows it in the notes page titled "Notice". The release
  body preview is removed; a release's text is never shown as the notice.
- Loading text, retry and the failure line follow the kind; the failure
  line for a missing notice says so.

## Part 9 — Logging: what happened, at the right level, to a file

*Files:* `src/main.rs`, `src/app.rs`, the operation sites listed below,
`Docs/logging/LOG_LEVELS.md`.*

- The filter names all three crates (`…=info` for the binary,
  `launcher_core` and `folamc-screens`), so the existing INFO lines are
  no longer dropped; verbose raises all three to debug.
- A second fmt layer writes `<data folder>/logs/launcher.log` through a
  small `MakeWriter` (no new dependency); stdout is unchanged. The
  formatter gains the date.
- Events added (INFO): game launched with instance and pid, game exit code,
  Horizon launched, instance deleted, server created/saved/deleted, Java
  installed, update check result, update download started/finished with
  bytes. Events added (DEBUG): settings saved, command lines.
- Demoted: the preparer's per-line output (INFO → DEBUG), "Skin sign-in
  clicked" (INFO → DEBUG). Corrected: the XBL response body (ERROR → WARN,
  truncated), a Java provider refresh (ERROR → WARN), an icon download
  failure (DEBUG → WARN). The duplicate `eprintln!` in `app.rs` is removed.
- Nothing per frame is logged; DEBUG stays off by default.

## Part 10 — CLI: `-x`, `--sentence`, `--sentence-sub`

*Files:* `src/cli/shared.rs`, `mod.rs`, `help.rs`, `java_engine.rs`,
`rust_engine.rs` (+ tests).*

- `Args::parse` takes a flag table: each flag declares a short letter, its
  long sentence-style name, optional hidden aliases, its kind and one help
  line. `-x value`, `-x=value`, `--long value`, `--long=value` and `--`
  all parse; an unknown flag names the flags the command takes.
- Every command's flags are declared once in that table and `usage_line`
  is generated from it, so help cannot drift from the parser. The accepted
  but undocumented flags (`--world`, skin `--name`, the rust prepare layout
  flags, `--crash`) are documented.
- Renames, old names kept as hidden aliases: `--no-prepare` →
  `--skip-prepare`, `--no-instance` → `--skip-instance`, `--offline-name` →
  `--offline-player`, account `--offline <name>` → `--offline-profile
  <name>` (so `--offline` is a switch everywhere else). The rust server
  default-software line in help is corrected to Pumpkin.
- Unit tests cover each spelling and each alias.

## Part 11 — Env names: dayzmc → folamc

*Files:* `src/main.rs`, `settings.rs` (the hint under the log setting),
`launcher-core/src/data.rs` and `lib.rs`, `src/cli/help.rs`, `build.sh`,
`build.ps1`, `Docs/README.md`, `Docs/logging/LOG_LEVELS.md`,
`Docs/data/DATA_FOLDER.md`.*

- `DAYZ_MC_LOG` → `FOLAMC_LOG`, `DAYZ_MC_HOME` → `FOLAMC_HOME`,
  `DAYZMC_TARGETS` → `FOLAMC_TARGETS`.
- The old names still work for one release: each is read after the new
  name and logs a one-time WARN that it is deprecated.
- Unit test for the resolver: new name wins, old name falls back with the
  warning, neither set gives the default.

## Part 12 — Background shapes take the theme's colours

*Files:* `home_bg.rs`.*

- The fixed purple `PALETTE` is replaced by a table of theme roles
  (primary, primary/secondary/tertiary containers, secondary); each shape
  keeps its role and paints `color(role).opacity(alpha)` every frame, so
  the field follows every palette, mode and custom colour.
- Shape sizes go through `sx` so the field follows Compact UI like the rest
  of the page. The motion (rotation, drift, fade) is unchanged.
- Unit test: every shape's role is one of the table's and the cycle covers
  all of them.

## Part 13 — Patch notes

*Files:* `patches.md`.*

- A section per user-visible change above, in the file's own voice.

## Part 14 — Verification

- `cargo check --workspace --locked --all-targets`, the `launcher-core` and
  `folamc-screens` unit suites, `cargo fmt --check` and clippy on the
  workspace crates, a grep proving no `DAYZ_`/`DAYZMC` name is read outside
  the deprecated fallbacks, and an independent review of every diff against
  this plan. Findings are fixed in a commit of their own.

## Order and agents

Parts 1–2, 3, 4+7 and 8 are independent and land first, each from its own
worktree; 5 and 6 follow Part 4; 9, 10, 11 and 12 are independent of the
dialog work and land after the env rename (Part 11) so the logging filter
and the help text are written against the new names once. Four recon
agents produced the diagnosis; one agent implements each of the nine
implementation tracks; one reviewer audits the whole series.

## Results

Every part landed on `main` as its own commit, authored `xREJENx`, each
compile-checked on `main` with `cargo check --workspace --locked
--all-targets` (no errors; the three warnings that predate this round stay:
two unused variables in `src/cli/shared.rs`, one helper in a launcher-core
test). The `launcher-core` suite passes on the final tree (260 passed, 0
failed). The `folamc-screens` test binary does not link in the build sandbox
it was made in (no display libraries), so the headless view tests this round
added are compiled, not run; and no display was available, so the look of
the motion is unchecked. Both are the first things to try on a desktop.

| Part | Commit | What landed |
| :--- | :--- | :--- |
| Plan | `bb908e12` | This file. |
| 11 | `3dd3f255` | `FOLAMC_LOG`, `FOLAMC_HOME`, `FOLAMC_TARGETS`; the old names fall back and warn once. Ten unit tests. |
| 4 | `677e2b6c` | `reveal_between` in `preparing.rs`; the travel layer spans the window, so the pill's dialog lands where the travel says. |
| 7 | `ad9af635` | The pill's download icon no longer rotates; a click on the pill grows the dialog out of it on the bouncy spring. |
| 3 | `fb23ba54` | The Create server body has the scroll cap; software cards shrink and keep the check area only when selected. |
| 8 | `76b86c4b` | Fixed Patch Notes and Notice buttons; Patch Notes for the running version with the built-in file as fallback; Notice from the repository's `NOTICE`, one text row per line; the release-body preview is gone. |
| 1 | `6d5cf004` | One `ThemeStepper` chain with a latest-target slot; nothing advances inline; unit tests against a fake paint. |
| 2 | `cebc1520` | The colour pad, hue, hex field and saved palettes go through the request slot: one scheme build per frame. |
| 10 | `94c2899e` | `src/cli/flags.rs`: one option table per command drives parsing and help; every flag has a short form; four renames keep their old names as hidden aliases. |
| 12 | `7e6b4b3e` | The background shapes hold a `ColorRole` and paint it per frame. |
| 5 | `4c57ef36` | The Icon editor grows out of the big icon and shrinks back into it; `dialog_layer_over` gives the scrim a strength. |
| 6 | `76c4c3e7` | Create instance stays mounted and fades while the picker grows out of it; Cancel shrinks it back. |
| 9 | `97e47eee` | The filter covers all three crates; `logs/launcher.log`; the date on every line; the silent operations logged; the misplaced levels corrected. |
| 13 | `patches.md` commit | The patch notes for this round. |

Deviations from the plan, as reported by each part: the icon editor's scrim
press now stops propagation (every `dialog_layer` caller); the dialog bounds
are still recorded while the popup rises (Part 4's placement fix is what made
those bounds right); the log file opens after the data folder's legacy
rename so an early file cannot block it; the log's time is local; the
instance delete in `preparing.rs` is still unlogged. Not done: the Android
JNI library name `dayzmc_mobile_java` (not an environment variable) and the
crate name `dayz-horizon-m3`.
