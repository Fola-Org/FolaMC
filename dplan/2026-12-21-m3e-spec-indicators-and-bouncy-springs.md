# M3 Expressive spec pass: wavy progress indicators, bouncy springs, animation sweep

The follow-up to `test-3`, driven by the design-example sheets (slider
variants, the circular progress spec at sizes 40/44/48/52 with stroke 4/8,
gap 1.6, amplitude 15, and the wavy/straight indicator showcase). One
merged commit; verified with `cargo check --workspace` and the
`launcher-core` suite (39/39).

## 1. The progress indicators now follow the spec sheet

New canonical module `folamc_ui_kit::gui::progress`, painted with real
**stroked paths** (`PathBuilder::stroke` — no more cookie-shape stand-in):

- **Circular indicator** — stroked track ring (`secondaryContainer`)
  always visible behind the active arc (`primary`), separated by the
  spec's **1.6dp gap**. Spec sizes 40/44/48 wear a **4dp** stroke, 52
  wears **8dp**; compact in-dialog sizes keep a proportional stroke.
  - **Wavy variant**: the arc's radius oscillates as a sine anchored to
    the arc's own angle (crests travel with the rotation) with
    **amplitude = 15% of the wavelength**, wavelength = 36% of the size
    (~5 crests around the ring). Indeterminate adds a gentle ±18%
    amplitude breath so the wave stays alive without gaining speed.
  - **Rotation**: one calm lap per **1400ms** — the M3 cadence. The
    determinate sweep still grows 90°→330° with the fraction.
- **Linear indicator** — wavy variant rides the spec numbers: **4dp
  stroke, 3dp amplitude, 40dp wavelength** (≈10dp total wave height) on
  a straight `secondaryContainer` track; indeterminate is a travelling
  30% wave, determinate fills with the wave riding the leading edge.
  Width-fluid (draws across the element's bounds, nothing overflows).

The preparing dialog's step spinner and bars, and the Java picker's
install bar, now use these.

## 2. Bouncy springs (the M3E "bouncy" tier)

- New motion token **`expressive_bouncy_spatial`** (600ms, bezier
  0.34,1.56,0.28,1.00, spring damping **0.65**) in the kit's motion
  table — one damping step springier than the spatial tokens, matching
  M3 Expressive's expressive scheme where spatial springs overshoot and
  effects springs never do.
- `M3Motion::bouncy()` — the same analytical damped spring at damping
  0.65. The **Home hero and footer entrance** springs switched to it.
- JavaClient's remaining static surfaces now animate on it:
  - **Preparing dialog step rows** — staggered 90ms apart, slide-up +
    overshoot per row;
  - **Java picker body** — one bouncy appear (slide 10pt + fade);
  - **Notice banner** — drops in from above with the overshoot;
  - **Nav rail** — one-shot shared-axis entrance from the left.
- Already animated and kept: login morph spring, splash, root-screen
  shape veils, dialog SlideUp entrances, Home instance-card stagger,
  JDK warning entrance, `empty_state` stagger, Discover row stagger,
  details tab swap slide, ripples on every Material button.

## 3. "Fix all you done" — regression check of test-3

All four picture fixes survived the later `Java fix` commits and are
re-verified in place: scrim-lock while progress runs (`dismiss_on_scrim`
on preparing/java-picker/destination), the calm spinner (now the spec
wavy indicator), the removed Content tab, and the login card's
`OUTLINE_VARIANT` border + tonal page wash (the card wraps both the
welcome and Microsoft screens, so both get it).

## Verification

- `cargo check --workspace` — clean (one pre-existing dead-code warning
  on `pick_java_provider`).
- `cargo test -p launcher-core --lib` — 39/39 pass.
- Known upstream issue (unchanged): `folamc-ui-kit`'s `#[test]` cfg
  still trips the proc-macro recursion limit on this toolchain; not
  touched by this pass.
- GPUI has no element exit transitions, so the requested "disappear"
  voice exists today as the host-driven XML `Transition` (splash exit)
  and instant unmounts elsewhere; enter animations cover every surface.
