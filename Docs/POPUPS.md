# Popups: how every popup opens and closes

One rule, for every popup and every menu in the launcher.

## The rule

**A popup travels.** It grows out of the control that shows it — the button
that was clicked, the icon that was tapped, the pill in the top bar — and
it shrinks back into that control when it is closed with **X**, **Close**,
**Cancel**, the back arrow, Escape or a click outside it. A path that
leaves on its own (an install that started, a save that succeeded) does
not travel back: the popup leaves at once.

**A menu is a popup too.** It grows out of its trigger (the chevron, the
field) and shrinks back into it when dismissed by a click outside or
Escape. Choosing an item is an action: the menu leaves at once.

**The travel is one shape.** The window's edges, corner and colour move
from the control's to the popup's on the bouncy spring (the overshoot is
the bounce), and the popup's content travels inside the window. The
window is never an empty rectangle laid over the page: at the start it
*is* the control, at the end it *is* the popup. Its corners stay round
the whole way: the window paints them over what it carries, whatever
surface that paints of its own.

**A window is its popup's colour at the popup.** A kit dialog's surface —
its colour and the shadow it rests in — is what the window is there, and a
travel that carries one says nothing more (`Control::new` gives a control's
travel exactly that). A popup that is not a kit dialog says its own colour
(`Travel::ink`): the bounce grows the window past the popup, and the margin
that shows is the window's colour, which must be the popup's.

**The window carries the popup's shadow, and clips the popup.** The
carried popup is clipped to its own rectangle, so the kit dialog's own
shadow never paints inside the window during the bounce; the window paints
the popup's resting shadow (`Travel::elevation`, the kit dialog's level 3
by default) under itself, arriving with the popup's content, so the
hand-over to the plain dialog has no seam. A popup that rests flat or
brings its own shadow (the menus) gives `elevation::level0()`.

**The dim travels with the window.** The scrim behind a popup is the
travel's: none while the window is still the control, all of it under the
popup at rest, and in between ahead of the window — three quarters of the
dim is gone by half the way back. It never stays behind a popup that has
already left, and never flicks off in one frame.

**The way back starts at once.** A popup sent home leaves its place with a
push, so its first frame already moves. A spring easing out of rest
looked like a close that waited before it sucked in.

**A window travels to where the popup rests.** The target is the popup's
recorded *size* — width and height — placed by the plain layer's own rule
(centred: `resting_rect`) — never the rect a travel itself laid the popup
at, which moves every frame and made the window land in the wrong place
and jump. A travel names no width of its own: the kit, not the caller,
decides a dialog's width, and a window of a caller's width carried the
dialog cut, or beside a margin of window, for the whole settle of the
spring. The frame before anything is recorded the popup is laid out where
the plain layer rests it, unseen (`unseen`), and the window runs from the
next frame — so no visible window ever aims at anything but the popup's
own rect. While the window carries it the popup keeps its own size: the
box that carries it is a flex container, and a popup stretched to the
window's width would record that width as its own.

**Nothing else opens a popup.** No popup slides up, fades in dead, or
uses the kit's own overlay or menu motion.

## How to do it

1. **Record the control's bounds.** A `canvas` child of the control writes
   its bounds into a `RestingBounds` slot every time it paints
   (`job_pill_bounds` in `mod.rs` is the pattern). Record the popup's own
   bounds the same way while it is at rest.
2. **Keep a spring.** `M3Motion::bouncy(initial, now_ms)` on the view
   state; `set_target(1.0, now)` to open, `depart(0.0, now)` to close —
   the way back starts with a push — `sample(now_ms)` every frame; unmount
   when `is_settled()` at 0 (`PopupMotion` does all of this for a popup
   that keeps one).
3. **Draw the popup through the travel.** While the spring is not at
   rest, the surface is
   `container_transform(Travel::new(control, popup, r1, r2, content).at(u))`
   — add `.ink(control_colour, popup_colour)` when the control has a
   colour of its own (a tonal pill, an icon), and `.back(control, content)`
   when the control has content of its own that must show while the window
   returns to it. The window is a kit dialog's surface at the popup — the
   dialog's colour and the shadow it rests in — so a travel that carries
   one says nothing more (`Control::new` gives a control's travel the
   same). A popup that is anything else (a filled card, a plain box) gives
   its own surface: `popup_colour` is the colour it paints, and
   `.elevation(…)` the shadow it rests in (`elevation::level0()` for a flat
   one, or one that brings its own shadow) — the bounce grows the window
   past the popup, and the margin that shows is the window's colour, which
   must be the popup's. The window paints that shadow under itself, coming
   in with the popup's content (`window_shadow`), and clips the popup to
   the popup's own rectangle, so the popup's own shadow never shows inside
   it. `popup` is the popup's recorded size — width and height — where the
   plain layer rests it (`resting_rect`), never the rect the travel laid
   it at. At rest the surface is the plain popup.
4. **Mount it in a layer that spans the window, with the scrim of its
   travel.** `dialog_layer_travel(id, surface, close, enter = false,
   shade, at = u, cx)`; a `DialogTravel` hands the scrim back whole for
   `dialog_layer_scrim`. The close handler sends the popup home; it does
   nothing while a travel is already running. `shade` is 0 for a popup
   stacked on another popup's layer (the layer beneath carries the one
   scrim). `dialog_layer_over` is for a popup that is simply there and
   simply gone — one no control opened — and fades in on its own. Layers
   stack in the order the root mounts them, and a popup opened under one
   still on screen shows beneath it. The Instances page's dialogs mount
   above the client root's dialog layers, so the quick-create key leaves
   them be (`instances_dialog_shown`), and opening Create instance drops a
   Create group dialog that is on screen (`drop_create_group_dialog`)
   rather than let it sit on top of Create instance until its travel ended.
5. **Menus:** `SuckMenu` (`suck_menu.rs`) does 1–4 for a `MaterialMenu`
   and places it under its trigger with `menu_rest`.

The helpers live in `src/lib/screens/src/javaclient/preparing.rs`
(`container_transform`, `Travel`, `Travel::elevation`, `dialog_surface`,
`window_shadow`, `window_at`, `anchor`, `content_opacity`, `back_opacity`,
`mix`, `Scrim`, `travel_shade`, `fading`, `unseen`),
`src/lib/screens/src/javaclient/dialogs.rs` (`resting_rect`, `Control`) and
`suck_menu.rs`.
Their unit tests pin the shape.

A popup that leaves for somewhere else on screen rather than for a control
— a download minimised to the top bar's pill — travels the same way
between its own rect and the pill's (`PreparePhase`, `rust_job::JobPhase`).

## Reduced motion

`cx.reduce_motion()` is honoured: with reduced motion on, a popup is
simply there and simply gone — the same bounds, no travel.

## The guard

`scripts/ci/check_popups.py` runs in the build workflow and fails the
build on `DialogAnimation::SlideUp`/`SlideDown`, `.modal(true)`,
`MenuPopup::new(` and a `SplitButton` that owns a `.menu(` anywhere under
`src/lib/screens/src/javaclient/`. To keep one of those on purpose, end
the line with `// popups: allow — <the reason>`; a waiver without a
reason, or on a line that breaks no rule, fails too.

Run it yourself: `python3 scripts/ci/check_popups.py`
(`--self-test` checks the checker).
