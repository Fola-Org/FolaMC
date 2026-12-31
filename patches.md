# What changed

Popups and menus grow out of what was clicked and shrink back into it, the Rust job's Status Menu and Build Status are two windows, the Discover project page is a popup on both engines, and a checker keeps the rule.

## Popups, menus and the job's windows

- **Every travel carries its popup.** The window a popup grows and shrinks through now holds the popup's content on the way and takes the colour of the control it comes from and of the popup it becomes, instead of an empty dark box (Status Menu out of the pill, Icon editor into the icon, Choose a destination back into Create instance).
- **The Status Menu and the Build Status are two windows.** Show build grows the Build Status out of its own button as a separate window beside the Status Menu, with Copy and Close; Continue in background shrinks the menu into the top-bar pill carrying its content while the panel shrinks into its button.
- **Discover opens a popup on both engines.** A project's page grows out of its Install button and shrinks back into it on Close.
- **Menus grow out of their trigger.** The Play split button's menu, the account menu and the form dropdowns (version, loader, Java, memory and permission pickers) open with a bounce out of their trigger and shrink back into it on an outside press or Escape.
- **Edit instance fits its fields.** A wider dialog; the path fields shrink inside the row so the Browse buttons stay in view, each field has one label, and the dialog grows out of the chevron that opened it.
- **The build log goes full screen, and a failed build says so.** Fullscreen grows every builder line into a window of its own with Copy; a build that fails shows **Build failed** with the compiler's lines, Copy log, Show log and Retry.
- **More popups out of their buttons.** Create instance, Import, Add account and Export instance grow out of the control that opened them and shrink back into it; the Home Create button, the Update button and the Add more menu grow out of their triggers, as do Discover's Sort and View pickers.
- **Reduced motion.** With the system setting on, every popup and menu is simply there and simply gone.
- **The rule is enforced.** Docs/POPUPS.md; the build fails on a popup that slides, a kit modal or a kit menu (`scripts/ci/check_popups.py`).

The theme keeps up with quick palette clicks, dialogs change shape instead
of flicking, the update menu has fixed Patch Notes and Notice buttons, the
log tells what happened, every CLI flag has a short form, the environment
variables carry the launcher's name, and the background shapes take the
theme's colours.

## Theme

- **Quick swatch clicks land on the last colour.** The palette transition
  used to run one frame chain per click and two chains froze the paint, so
  the page stayed on an old colour until a restart. One driver now carries
  the blend, and a click mid-flight retargets it from the colour on screen.
- **The colour pad applies every point.** A drag builds the palette once
  per frame instead of once per pointer point, so the theme follows the
  pointer without lagging behind it.
- **The background shapes take the theme's colours.** The shapes behind
  Home and Instances are painted from the palette's own roles, so they match
  every palette, mode and colour of your own.

## Dialogs

- **Icon editor grows out of the icon.** Customize (or a click on the big
  icon) opens the editor as a window that grows out of the icon; Cancel,
  Save and the close icon shrink it back into the icon instead of letting it
  vanish.
- **Create instance and Choose a destination are one window.** Pressing
  Create instance grows the dialog into the destination list; Cancel shrinks
  it back. Nothing is swapped out and replayed.
- **The Preparing dialog comes out of the pill.** "Download in background"
  still sinks the dialog into the top-bar pill; the pill's download icon no
  longer spins, and clicking the pill grows the dialog out of it with a
  bounce and it settles in place.

## Update menu

- **Patch Notes and Notice are fixed buttons** in the update popup's action
  bar, on every page but the download.
- **Patch Notes shows the version you are running** — the release's
  `patches.md`, or the copy built into the launcher when it cannot be
  downloaded. Every version card keeps its own Patch Notes.
- **Notice shows the repository's NOTICE file** — the third-party components
  and their licences. A release's text is no longer shown as the notice.

## Create server

- **The card fits the window.** The Create server dialog scrolls when the
  window is short, so the EULA checkbox and the Create button stay
  reachable, and the software cards shrink instead of pushing the row wider.

## Logging

- **The log is written to a file:** `logs/launcher.log` in the launcher's
  data folder, with the date on every line, as well as to the terminal.
- **It says what happened.** Sign-ins, instances created and deleted, games
  launched with their process id and exit code, servers saved, Java
  installed, update checks and downloads are recorded at INFO; detail sits
  at DEBUG and stays off unless asked for.
- **`FOLAMC_LOG`** replaces `DAYZ_MC_LOG`; `FOLAMC_HOME` replaces
  `DAYZ_MC_HOME` and `FOLAMC_TARGETS` replaces `DAYZMC_TARGETS`. The old
  names still work for now and log a note that they are going away.

## Command line

- **Every flag has a short form and a long name:** `-i --instance`,
  `--loader-version`, `--quick-play-singleplayer`. The help text is
  generated from the same table the parser reads, so the two agree.
- **Renames, old names still accepted:** `--skip-prepare` (was
  `--no-prepare`), `--skip-instance` (was `--no-instance`),
  `--offline-player` (was `--offline-name`) and `--offline-profile` for the
  account command.
- A wrong option exits with the command's usage line.

## Earlier


## The update popup

- **Updates open in a popup** with three pages: it checks the channel's
  release page, lists every published version newest first, and then
  downloads the chosen update — all inside the one window.
- **Every version has a card** with its version, its track number in
  parentheses, the day it was published, and whether it is the version
  you are running, an update, or an older build.
- **Patch Notes** sits on every card and downloads that version's
  `patches.md` (this file), formatted.
- **Back, Refresh and Update** line the top. Update installs the latest
  version; its dropdown can install the version you selected instead.
- **The updater opens with the file ready.** The popup downloads the
  update itself and hands the finished file to the updater, which swaps
  it in without downloading again.

## Waiting bars

- The waiting (indeterminate) bar is now the classic **running line**: a
  short bar grows and shrinks as it crosses the track, then a second one
  follows it — the Material 2 timing, drawn in the launcher's own colors.
- A bar that knows its progress fills from left to right, and the
  download page shows the bytes and the percentage beside it.

## Versions

- The version line is composed as `<version> <channel> <label>`, so a
  Beta reads `0.1.2 Beta 3`, and the track is shown as a number in
  parentheses: `(6)`.
- A Beta build reads the Beta channel's release page by default; the
  Release channel stays one switch away.

## License

- FolaMC is distributed under an **All Rights Reserved** license. The
  Horizon engine it launches remains a separate, open-source program
  under the LGPL; see `NOTICE` in the repository.
