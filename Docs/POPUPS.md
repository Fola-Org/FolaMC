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
*is* the control, at the end it *is* the popup.

**Nothing else opens a popup.** No popup slides up, fades in dead, or
uses the kit's own overlay or menu motion.

## How to do it

1. **Record the control's bounds.** A `canvas` child of the control writes
   its bounds into a `RestingBounds` slot every time it paints
   (`job_pill_bounds` in `mod.rs` is the pattern). Record the popup's own
   bounds the same way while it is at rest.
2. **Keep a spring.** `M3Motion::bouncy(initial, now_ms)` on the view
   state; `set_target(1.0, now)` to open, `set_target(0.0, now)` to close;
   `sample(now_ms)` every frame; unmount when `is_settled()` at 0.
3. **Draw the popup through the travel.** While the spring is not at
   rest, the surface is
   `container_transform(Travel::new(control, popup, r1, r2, content).at(u))`
   — add `.ink(control_colour, popup_colour)` when the control has a
   colour of its own (a tonal pill, an icon), and `.back(control, content)`
   when the control has content of its own that must show while the window
   returns to it. At rest the surface is the plain popup.
4. **Mount it in a layer that spans the window.**
   `dialog_layer_over(id, surface, close, enter = false, shade, cx)`. The
   close handler sets the target to 0; it does nothing while a travel is
   already running. `shade` is 0 for a popup stacked on another popup's
   layer (the layer beneath carries the one scrim).
5. **Menus:** `SuckMenu` (`suck_menu.rs`) does 1–4 for a `MaterialMenu`
   and places it under its trigger with `menu_rest`.

The helpers live in `src/lib/screens/src/javaclient/preparing.rs`
(`container_transform`, `Travel`, `window_at`, `anchor`, `content_opacity`,
`back_opacity`, `mix`) and `suck_menu.rs`. Their unit tests pin the shape.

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
