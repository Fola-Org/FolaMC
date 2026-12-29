# What changed

The update menu is a popup of its own now, waiting bars move the way
Material 2 meant them to, and the version line reads the way a release is
named.

## The update popup

- **Updates open in a popup** with three pages: it checks the channel's
  release page, lists every published version newest first, and then
  downloads the chosen update — all inside the one window.
- **Every version has a card** with its version, its track number in
  parentheses, the day it was published, and whether it is the version
  you are running, an update, or an older build.
- **Patch Notes and Notice** sit on every card. *Patch Notes* downloads
  the version's `patches.md` (this file) and shows it formatted; *Notice*
  shows the release page's own notes.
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
  under the LGPL; see `NOTICE.md` in the repository.
