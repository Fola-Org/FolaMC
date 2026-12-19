# Android UI parity + polish: every page, alignment, motion

Date: 19.12.26
Branch: main
Commit: 19.12.26/32 (sub-commits 32-x)

## User report

"Android installed successfully but the gui is bad, the alignment is bad, a lot of
page is not available — make it use entirely launcher ui sized into android ui,
not only some ui but entirely every ui, and animation is bad as well — search web
and fix it, also test the ui, search test the ui until it's good and commit."

## Audit findings (root causes)

1. **Settings unreachable on phones (the "pages not available" bug).**
   `SettingsLayer.build()` mounts the section picker nav pane with width
   `Ui.dp(0)` + `GONE` on non-two-pane devices, and `onBack()` merely toggles
   that invisible pane's visibility, always returning `true`. Result: phones see
   exactly one settings section (Account); the other 10 sections
   (Appearance, Launch, Advanced, Resources, Troubleshooting, Java installation,
   Minecraft, Java options, Mobile, Graphic engine) cannot be reached, and the
   system back button is trapped inside Settings forever.
2. **No motion anywhere.** Screen changes (`MainActivity.show*`) call
   `clearScreens()` and mount instantly; tab switches in `MainView.setSelected`
   do `removeAllViews()` + `addView()` with no transition; dialogs pop with the
   platform default; the desktop's M3 expressive springs (M3Motion, morph
   transitions) have no Android voice.
3. **Alignment/layout debt.** Platform `android.widget.Button` widgets paint the
   framework's gray/bordered chrome over the dark theme; the topbar stacks
   title + engine pill + version + account chip + two icon buttons and overflows
   narrow phones; the nav rail centers items with springs top/bottom while the
   bottom bar has no active indicator; paddings/margins vary per file.
4. **Gallery / Servers** are placeholders on the desktop too, but the Android
   placeholders are plain; every other desktop surface (Home, Discover, Skins,
   Settings 11 sections, Create/Import/Add-account/Icon-editor/Version-picker
   dialogs) must keep full parity on the phone.

## Plan

### A. Motion toolkit (`ui/Motion.java`)
Web-researched Material 3 expressive motion, implemented framework-only
(no AndroidX):
- `Motion.EMPHASIZED`, `STANDARD`, `DECELERATE`, `ACCELERATE` cubic-bezier
  interpolators (M3 easing tokens) + a damped-spring `SpringInterpolator`
  (physical oscillator, damping ratio 0.9, stiffness ~380) for expressive pops.
- `Motion.screenIn/screenOut` — shared-axis X page transitions (30% slide + fade,
  emphasized easing), used by `MainActivity.show*` (login -> mode select -> main
  and back).
- `Motion.tabIn` — directional tab transitions (delta sign picks slide axis).
- `Motion.stagger(ViewGroup)` — fade+rise stagger for lists/cards (Home hero,
  instance cards, Discover rows, Settings sections).
- `Motion.press(View)` — M3 expressive press scale (0.96) on touch.
- `Motion.popIn(View)` / `Motion.popOut(View, Runnable)` — dialog content
  scale 0.85 -> 1 with spring overshoot; reverse before dismiss.
- `Motion.seen` flag: harness instant-completes everything (UI tests render
  final states deterministically).

### B. Shell (`MainView`, `MainActivity`)
- Replace every platform `Button` with styled `TextView` pills (no framework
  chrome, ripple + press scale).
- Topbar: fixed 56dp height, single logout action, account chip ellipsizes,
  version pill hidden on narrow phones — no overflow.
- Bottom bar: M3-style 80dp bar, 64x32 active indicator pill that morphs
  (animate translation/scale), labels always visible, press scale on items.
- Rail (tablet): same indicator treatment, FAB 56dp spring-in.
- Tab switch: directional slide+fade; FAB scale-in on shell mount.
- `MainActivity` screens animate shared-axis X; splash fades+scales out.

### C. Settings (`SettingsLayer`) — fix reachability + phone flow
- Phones: Settings opens as the **section picker page** (11 rows, grouped
  Launcher / Java settings / Rust settings, staggered entrance); picking a
  section slides the section content in (section title in the top bar, back
  arrow returns to the picker). Back: section -> picker -> close.
- Tablets: master-detail as today, but section switches animate (fade+slide).
- Row/section spacing normalized; active nav row gets the animated pill.

### D. Pages
- **Home**: hero centered with consistent gaps; engine card, instances row and
  footer get the shared card radius/padding scale; stagger entrance; instance
  cards animate in.
- **Discover**: rows stagger on load + on page mount; controls row alignment.
- **Skins**: stagger preset chips; consistent header spacing.
- **Gallery / Servers**: restyled placeholder page (desktop copy verbatim,
  centered icon tile, stagger) — same as desktop.
- **Dialogs** (Create, Import, Add account, Icon editor, Version picker):
  uniform frame — width min(560dp, glass-32), rounded 28 `surfaceHigh`,
  scrim `theme.scrim`, spring pop-in/out on the content.

### E. UI testing (search-test loop)
`scripts/uitest/` — a desktop-JVM harness:
- `android-shim/`: a Java2D-backed implementation of the `android.*` surface the
  app uses (View/ViewGroup with a real measure+layout pass for LinearLayout /
  FrameLayout / ScrollView / HorizontalScrollView, TextView/ImageView/EditText,
  Canvas/Paint/GradientDrawable/RippleDrawable, ViewPropertyAnimator no-op,
  minimal org.json) so the **real app sources compile and render unmodified**.
- `Render.java`: instantiates each screen (Splash, Login, ModeSelect, Main +
  5 tabs, Settings picker + 11 sections, all dialogs) at 360x800dp (phone),
  800x1280dp (tablet landscape) and 1280x800dp (tablet), lays out, draws into
  PNGs under `Build/uitest/`.
- Loop: render -> visually inspect every PNG -> fix code -> re-render, until
  every page is aligned and complete. This catches the crash-class bugs
  (NPEs on missing natives) and the alignment issues before the device.

### F. Version + build
- Keep the version pipeline from 19.12.26/31-3 (APK versionName pulled from
  `src/version.rs` by `build.sh`, `FolaApp` pulls the runtime version from the
  `versionInfo` JNI — no ENV, no hardcode).
- Rebuild the APK via `build.sh` (Android target); verify size grows with the
  new UI and `unzip -l` shows `lib/arm64-v8a/libdayzmc_mobile_java.so`.
- Commit as `19.12.26/32` (+ sub-commits) and push with the PAT.

## Acceptance

- Phone: all 5 tabs, Settings picker + 11 sections reachable, back never traps.
- Tablet: rail + two-pane settings render correctly.
- Every screen/dialog has M3 expressive motion; no platform chrome.
- UI-test renders (3 sizes) visually verified page by page.
- APK builds with version from `version.rs`, ships the native `.so`.

## Result (19.12.26/32)

- Motion toolkit shipped (`ui/Motion.java`): M3E spring-to-curve tokens,
  shared-axis screen flow, directional tab slides, stagger entrances,
  press-scale, dialog pop in/out, layer fades.
- Shell: M3 bottom bar (64x32 active indicator pills, morph), rail with
  brand + version + FAB, 56dp topbar without overflow, no platform Button
  anywhere (all styled pills).
- Settings: phone picker page + back routing (section -> picker -> close),
  two-pane split fixed (detail no longer covers the master pane), all 11
  sections reachable and verified.
- The UI harness (scripts/uitest/) rendered all 25 pages at phone 360x800,
  tablet 800x1200 and tablet-landscape 1000x640; the loop found and fixed
  9 real bugs before the device build:
  1. splash never removed itself (frozen splash)
  2. phone settings picker was a 0-width invisible pane; back trapped
  3. settings layer never removed on close
  4. SkinRenderer FACE_CORNERS[fi*4+4] AIOOBE — crashed every Skins visit
  5. settings nav row label cast to the wrong container
  6. switchRow drew its label twice
  7. instance cards blew up to unbounded width (MATCH in wrap-content row)
  8. create-dialog option cards collapsed (params overwritten by one-arg
     addView)
  9. two-pane settings detail pane painted over the master pane
- Build: `Build/android/FolaMC-0.1.0_1a-arm64.apk` (7.26 MB) — versionName
  0.1.0_1a pulled from `src/version.rs` (no ENV), full launcher-core .so
  (7.0 MB) packaged under lib/arm64-v8a, minSdk 21 / targetSdk 34.
