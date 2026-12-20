# Picture-fix pass: login black box, sped spinner, scrim dismiss, Content tab removal, animation coverage

Nightly-slot test pass driven by the five screenshot reports. One merged
commit; every fix verified with `cargo check --workspace` and the
`launcher-core` unit suite (39/39).

## 1. Why 736 crates in one launcher build (`Building 265/736`)

The launcher's own tree is 4 crates; the other ~720 are third-party
dependency graph, and they are NOT "useless crates that are never
called":

- **Reachable and needed (616 of 727 locked)**: the `gpui-kit` stack
  pulls the whole platform matrix — `gpui-pre-platform` / `gpui-fast-
  platform` depend on the Linux (Wayland + X11), macOS (objc2) and
  Windows backends at once, plus `wgpu` (GPU), `resvg`/`usvg`/`fontdb`
  (SVG + font rendering inside gpui-component), and `reqwest`+`rustls`
  +`tokio` for downloads. A GUI app on 3 desktop platforms with a
  browser-grade renderer simply has a graph this size.
- **Dead entries in Cargo.lock (111)**: windows-targets triples, the
  `objc2-*` family, `zbus`/`atspi`/`accesskit` — these are *lock*
  entries for other platforms' target-specific deps. Cargo still
  resolves them into the lock but only compiles the ones the current
  target needs. That is why the build says 736 units but far fewer
  actually matter per platform.
- Biggest single contributors measured from the lock graph:
  `rust-i18n` (56-crate closure), `resvg` (50), `smol` (32), `notify`
  (21), `lsp-types` (15) — all pulled by `gpui-component`, not by the
  launcher, so the launcher cannot prune them without forking the kit.
- The previous commit (test-2) already addressed the *wall time* of
  this graph via `[profile.release.package."*"] opt-level = 1` with
  runtime-hot islands pinned at 3. Nothing further can be cut from the
  launcher's own manifests without losing features; the remaining lever
  is upstream (feature-gating gpui-component).

Conclusion: no "useless crates" were removed by force — the ones truly
not called are platform-conditional lock entries that never compile on
the active target.

## 2. Picture 1 — login "black box"

On dark themes the login card (`SURFACE_CONTAINER_HIGH`) sat on a plain
`SURFACE` page: both render near-black and the whole login menu read as
one opaque black box. Fix in `loginscreen/mod.rs`:

- the page behind the card is now a tonal wash (SURFACE lerped 50%
  toward SURFACE_CONTAINER_LOW), so the card visibly floats;
- the card wears a 1px `OUTLINE_VARIANT` border so its silhouette is
  readable on every theme;
- the M3E purple shape deco and the morph spring are unchanged.

## 3. Picture 2 — "super fucking sped" spinner

`m3_circular_download` rotated once every **1200 ms** — too fast,
reading as a flicker-whirl. Now **1400 ms per lap** (the standard M3
indeterminate cadence): one calm continuous sweep. The sweep-angle
progress fill is kept.

## 4. Picture 3 — scrim click closes the progress popup

`MaterialDialog`'s default is `dismiss_on_scrim: true`. While a flow is
running, the preparing dialog, the Java picker (while installing) and
the destination dialog (while creating) now pass
`.dismiss_on_scrim(false)` so clicking the dim backdrop cannot hide
in-flight progress. Escape still closes; finished/failed states stay
scrim-dismissable.

## 5. Picture 4 — Content section removed

`DetailTab::Content` (the combined "everything installed" overview for
Vanilla instances) is deleted. Vanilla now shows the concrete
categories directly: **Mods / Screenshots / Resourcepacks / World /
Console** (Modded adds Shaderpacks). All routing — scans, Discover
browse targets, import prompts, Add-more menus, empty states — moves to
the concrete tabs, and the "No content installed" empty state is gone
with the tab itself.

## 6. Animation coverage (no UI without animation)

- **Home instance cards**: each card now enters on the shared
  ease-out-back stagger (`content_anim_progress`) with a 6pt slide +
  fade — previously they popped in statically.
- **JDK runtime warning**: enters with the expressive fast-spatial
  token (10pt slide + fade, overshoot bounce) via `with_animation`.
- **`empty_state` (GUI lib)**: icon → title → body now stagger in on
  the expressive fast-spatial curve (0/110/200 ms delay gates), used by
  every details tab, Discover placeholder and Screenshots pane.
- **Details tab swap**: the tab-content fade gained a directional slide
  (8pt) so switching tabs is an expressive swap, not a hard cut.
- Already animated and kept: login morph spring, splash entrance,
  root-screen morphs with shape veils, dialog SlideUp entrances,
  Discover row stagger, Instances entrance, Settings panel/section
  springs, ripple on every Material button.

## Verification

- `cargo check --workspace` — clean (one pre-existing dead-code warning
  on `pick_java_provider`).
- `cargo test -p launcher-core --lib` — 39/39 pass.
- `cargo test -p folamc-ui-kit --lib` — blocked by a pre-existing
  upstream proc-macro issue (`#[test]` expansion blows the recursion
  limit / segfaults rustc on this toolchain); reproduces identically on
  the parent commit, not introduced by this pass.
