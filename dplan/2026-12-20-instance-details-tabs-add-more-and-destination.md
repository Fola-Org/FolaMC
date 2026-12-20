# Instance details, content tabs, "Add more...", and the create destination dialog

Date: 2026-12-20
Scope: the UI & Interaction Revamp Plan, §3.1, §4 (drop-target fixes), §6, §7 and §8.

## What this plan delivers

The Instances tab's tiles were inert on click (only hold-and-drag and the
right-click menu worked), and instance creation always landed in No
group. This round completes the plan's instance-management story:

1. **§6 — instance cards open a details view.** A plain click on a tile
   (press + release under the 250 ms hold threshold, no movement) opens a
   dedicated details view; the tile menu's "Open" action does the same;
   the Home page's instance cards are clickable too. The header shows
   the icon, name, loader, game version, group and a Ready / Not prepared
   status chip, with the primary action — **Prepare** while unprepared
   (runs the same flow as create), **Play** once prepared (the launch
   pipeline lands with the engine, so it reports that instead of
   pretending). A back button returns to the Instances list, and the
   selected instance is preserved while switching its tabs.

2. **§7 — content tabs by instance type.** Vanilla instances show
   Content / Screenshots / Resourcepacks / World / Console; every
   non-Vanilla loader counts as Modded and shows Mods + Shaderpacks
   instead of Content. Every tab is scoped to the selected instance's
   own `minecraft/` folders, listings are cached in the view state and
   re-scanned on open / tab switch / import / delete (never per frame),
   tab switches get a subtle ~260 ms content fade (no full page
   re-entrance), and the Console tab tails *that* instance's
   `minecraft/logs/latest.log` (last 160 lines).

3. **§8 — "Add more..." replaces section-level add controls.** Each
   category that supports adding content carries a top-right
   **Add more...** action: Mods and Content open a menu with *Browse*
   (category-aware: jumps Discover to the tab serving that content type —
   Mods / Resource Packs / Data Packs / Shaders) plus *Import from
   file...*; Resourcepacks / Shaderpacks / World import directly (the
   catalog has no browse for them yet). **Screenshots are view/manage
   only** — no Add more... or Browse action anywhere on the tab. Imports
   copy files (or folders) into the instance on the background executor,
   never overwrite (name (2), name (3), ...), then refresh the category
   and report success/failure. Content-tab uploads route by what was
   picked: `.jar` → mods, `.zip` → resourcepacks, folders → saves.

4. **§3.1 — the create-instance destination dialog.** Both creation
   flows (custom setup and Upload modpack) now stop at a
   "Choose a destination" dialog before completing creation: every
   existing group (with its member count), the always-present **No
   group**, and **Create new group** (which reveals a validated name
   input — empty / `..` / separators / duplicates are rejected inline).
   The dialog works with zero groups, the selected destination is
   marked with a radio glyph before confirming, and confirming creates
   the group folder when asked, then the instance inside the chosen
   group — the prepare flow takes over exactly as before.

5. **§4 fixes riding along.** The "No group" area is now a real recorded
   drop target (releasing over it de-groups the tile instead of
   anywhere-outside doing so), the group header / groupless area under
   the dragged tile highlights as a valid drop target, and releasing
   outside every drop target cancels the drag and leaves the tile where
   it was — the plan's "restore on invalid release" rule. The
   Discover-install path still creates instances in No group (it is an
   install action, not a create flow) — noted as a follow-up decision.

## Open decisions resolved (plan §12)

- **Which loaders count as Modded** — any loader other than "Vanilla"
  (Fabric / NeoForge / Forge / Quilt / the modpack flow's "Modpack"
  label): they get the Mods + Shaderpacks tab set.
- **Does the content browser support category filters** — the catalog
  serves Mod and Modpack only; Resource Packs / Data Packs / Shaders
  Discover tabs exist but are placeholders. Browse therefore routes to
  the right category tab (Mods live today), and local import is the
  always-available path.
- **Where instance/group data lives** — on-disk folders under
  `java/instances/` plus `instance.json` (no storage changes needed;
  the details view only reads/writes real folders).
- **"Content" for Vanilla** — resolved as the combined
  everything-installed overview (mods, datapacks, resource packs,
  shader packs and worlds, each badged), with smart upload routing.
- **Touch input** — out of scope for the desktop GPUI surface; the
  pointer lifecycle (press → threshold → drag → drop/cancel) is what
  the plan's mouse flow requires.

## Verification

- `cargo check --workspace --tests` clean, zero warnings.
- `cargo test -p launcher-core` 39/39 green (the GPUI shell test binary
  links X11 dev libs the sandbox lacks; logic tests live in the
  GPUI-free crate).
- `cargo clippy --workspace --tests` produces exactly the pre-existing
  HEAD warning set — no new warnings.
- Fixed en route: `skin3d.rs`'s test module imported
  `crate::lib::javaclient::...` (a path from before the workspace
  split) — it now resolves in the screens crate, so the lib test
  target compiles again.
