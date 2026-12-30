//! Touch and key translation.
//!
//! A phone has no mouse and usually no keyboard. The shell forwards raw
//! touch and key events; this module turns them into what a desktop game
//! expects:
//!
//! - a **virtual cursor** the finger moves — absolutely when the game has
//!   not grabbed the mouse (menus), by relative deltas when it has (the
//!   game turns motion into looking around);
//! - a **tap** as a left click, a **long press** as a right click, a
//!   two-finger drag as scrolling;
//! - Android key codes mapped onto the GLFW key table (extracted from
//!   the exact constants the game's LWJGL component defines).
//!
//! The translation is pure arithmetic over an [`TouchInput`] state, so it
//! is unit-tested without a device.

use crate::events::Event;

// GLFW actions and buttons (the component's own constants).
pub const GLFW_RELEASE: i32 = 0;
pub const GLFW_PRESS: i32 = 1;
pub const GLFW_REPEAT: i32 = 2;
pub const GLFW_MOUSE_LEFT: i32 = 0;
pub const GLFW_MOUSE_RIGHT: i32 = 1;
pub const GLFW_MOUSE_MIDDLE: i32 = 2;
pub const GLFW_KEY_UNKNOWN: i32 = -1;

// GLFW modifier bits.
pub const GLFW_MOD_SHIFT: i32 = 1;
pub const GLFW_MOD_CONTROL: i32 = 2;
pub const GLFW_MOD_ALT: i32 = 4;
pub const GLFW_MOD_SUPER: i32 = 8;
pub const GLFW_MOD_CAPS_LOCK: i32 = 16;
pub const GLFW_MOD_NUM_LOCK: i32 = 32;

// Android meta-state bits (the shell forwards `KeyEvent.getMetaState()`).
pub const META_SHIFT_ON: i32 = 0x0000_0001;
pub const META_ALT_ON: i32 = 0x0000_0002;
pub const META_CTRL_ON: i32 = 0x0000_1000;
pub const META_META_ON: i32 = 0x0001_0000;
pub const META_CAPS_LOCK_ON: i32 = 0x0010_0000;
pub const META_NUM_LOCK_ON: i32 = 0x0020_0000;

/// What the shell reports about one pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Down,
    Move,
    Up,
    /// The shell's periodic tick — fires a long press when the finger
    /// has stayed down long enough without moving.
    Tick,
    /// The system cancelled the gesture (a popup took the pointer).
    Cancel,
}

/// Timing and distance rules of the gesture recogniser, in pixels and
/// milliseconds. The shell scales the distances with the device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GestureConfig {
    /// A press shorter than this is a tap.
    pub tap_ms: u64,
    /// A press held at least this long is a right click.
    pub long_press_ms: u64,
    /// Movement beyond this (px) cancels tap and long-press recognition.
    pub slop_px: f32,
    /// Pixels of two-finger travel per scroll unit.
    pub scroll_px_per_unit: f32,
}

impl Default for GestureConfig {
    fn default() -> Self {
        GestureConfig { tap_ms: 220, long_press_ms: 450, slop_px: 14.0, scroll_px_per_unit: 48.0 }
    }
}

/// One finger being tracked.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Track {
    start_x: f32,
    start_y: f32,
    x: f32,
    y: f32,
    down_ms: u64,
    moved: bool,
    long_fired: bool,
}

impl Track {
    fn new(x: f32, y: f32, now_ms: u64) -> Track {
        Track { start_x: x, start_y: y, x, y, down_ms: now_ms, moved: false, long_fired: false }
    }

    fn move_to(&mut self, x: f32, y: f32, slop: f32) {
        self.x = x;
        self.y = y;
        if (x - self.start_x).hypot(y - self.start_y) > slop {
            self.moved = true;
        }
    }
}

/// The touch translator for one game window.
#[derive(Debug)]
pub struct TouchInput {
    width: f32,
    height: f32,
    cursor_x: f32,
    cursor_y: f32,
    grabbed: bool,
    config: GestureConfig,
    /// The primary finger (the one that decides tap / long press).
    primary: Option<Track>,
    /// A second finger on the screen: two-finger mode (scrolling).
    second: Option<(f32, f32)>,
}

impl TouchInput {
    /// A translator for a `width` × `height` window with the cursor centred.
    pub fn new(width: f32, height: f32) -> TouchInput {
        TouchInput {
            width,
            height,
            cursor_x: width / 2.0,
            cursor_y: height / 2.0,
            grabbed: false,
            config: GestureConfig::default(),
            primary: None,
            second: None,
        }
    }

    pub fn with_config(mut self, config: GestureConfig) -> TouchInput {
        self.config = config;
        self
    }

    /// The window's pixel size changed: keep the cursor inside.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.width = width.max(1.0);
        self.height = height.max(1.0);
        self.clamp_cursor();
    }

    /// The game grabbed (or released) the mouse: in grab mode the finger
    /// moves the cursor by deltas instead of jumping to it.
    pub fn set_grabbed(&mut self, grabbed: bool) {
        self.grabbed = grabbed;
    }

    pub fn grabbed(&self) -> bool {
        self.grabbed
    }

    /// The virtual cursor, in window pixels.
    pub fn cursor(&self) -> (f32, f32) {
        (self.cursor_x, self.cursor_y)
    }

    /// `glfwSetCursorPos`: place the cursor (the game recentres it).
    pub fn set_cursor(&mut self, x: f32, y: f32) -> Vec<Event> {
        self.cursor_x = x;
        self.cursor_y = y;
        self.clamp_cursor();
        vec![Event::CursorPos { x: self.cursor_x as f64, y: self.cursor_y as f64 }]
    }

    fn clamp_cursor(&mut self) {
        self.cursor_x = self.cursor_x.clamp(0.0, self.width);
        self.cursor_y = self.cursor_y.clamp(0.0, self.height);
    }

    fn cursor_event(&self) -> Event {
        Event::CursorPos { x: self.cursor_x as f64, y: self.cursor_y as f64 }
    }

    /// Feed one pointer event at (`x`, `y`) in window pixels. Returns the
    /// game events the gesture produced (possibly none).
    pub fn motion(&mut self, motion: Motion, pointer: u32, x: f32, y: f32, now_ms: u64) -> Vec<Event> {
        let mut out = Vec::new();
        // A second finger switches to two-finger scrolling.
        if pointer != 0 || self.second.is_some() {
            self.second_finger(motion, x, y, &mut out);
            return out;
        }
        match motion {
            Motion::Down => {
                self.primary = Some(Track::new(x, y, now_ms));
                if !self.grabbed {
                    self.cursor_x = x;
                    self.cursor_y = y;
                    self.clamp_cursor();
                    out.push(self.cursor_event());
                }
            }
            Motion::Move => {
                if let Some(track) = self.primary.as_mut() {
                    let (old_x, old_y) = (track.x, track.y);
                    track.move_to(x, y, self.config.slop_px);
                    if self.grabbed {
                        // Relative: the finger drags the cursor by its
                        // travel; the game reads the travel as looking.
                        self.cursor_x += x - old_x;
                        self.cursor_y += y - old_y;
                    } else {
                        self.cursor_x = x;
                        self.cursor_y = y;
                    }
                    self.clamp_cursor();
                    out.push(self.cursor_event());
                }
            }
            Motion::Tick => {
                if let Some(track) = self.primary.as_mut() {
                    if !track.long_fired && !track.moved && now_ms.saturating_sub(track.down_ms) >= self.config.long_press_ms {
                        track.long_fired = true;
                        out.extend(Self::click(GLFW_MOUSE_RIGHT));
                    }
                }
            }
            Motion::Up => {
                if let Some(track) = self.primary.take() {
                    let held = now_ms.saturating_sub(track.down_ms);
                    if !track.long_fired && !track.moved && held < self.config.tap_ms {
                        out.extend(Self::click(GLFW_MOUSE_LEFT));
                    }
                }
            }
            Motion::Cancel => {
                self.primary = None;
                self.second = None;
            }
        }
        out
    }

    fn second_finger(&mut self, motion: Motion, x: f32, y: f32, out: &mut Vec<Event>) {
        match motion {
            Motion::Down => {
                self.second = Some((x, y));
                // A second finger cancels any tap the first was about to be.
                if let Some(track) = self.primary.as_mut() {
                    track.moved = true;
                }
            }
            Motion::Move => {
                if let Some((old_x, old_y)) = self.second {
                    let dx = (x - old_x) / self.config.scroll_px_per_unit;
                    let dy = -(y - old_y) / self.config.scroll_px_per_unit;
                    self.second = Some((x, y));
                    if dx != 0.0 || dy != 0.0 {
                        out.push(Event::Scroll { dx: dx as f64, dy: dy as f64 });
                    }
                }
            }
            Motion::Up | Motion::Cancel => {
                self.second = None;
                if matches!(motion, Motion::Cancel) {
                    self.primary = None;
                }
            }
            Motion::Tick => {}
        }
    }

    /// A press-and-release pair at the current cursor.
    fn click(button: i32) -> [Event; 2] {
        [
            Event::MouseButton { button, action: GLFW_PRESS, mods: 0 },
            Event::MouseButton { button, action: GLFW_RELEASE, mods: 0 },
        ]
    }

    /// A mouse pointer moved over the window without a button: the
    /// cursor follows it absolutely, grabbed or not (a real mouse is a
    /// pointer, not a finger).
    pub fn hover(&mut self, x: f32, y: f32) -> Vec<Event> {
        self.cursor_x = x;
        self.cursor_y = y;
        self.clamp_cursor();
        vec![self.cursor_event()]
    }

    /// A mouse event from a real peripheral (the shell forwards USB/Bluetooth
    /// mice and styluses as absolute positions with a button).
    pub fn mouse_button(&mut self, button: i32, action: i32, mods: i32) -> Vec<Event> {
        vec![Event::MouseButton { button, action, mods }]
    }

    /// A scroll from a mouse wheel (already in units).
    pub fn wheel(&mut self, dx: f32, dy: f32) -> Vec<Event> {
        vec![Event::Scroll { dx: dx as f64, dy: dy as f64 }]
    }
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

/// Map an Android `KeyEvent.KEYCODE_*` to the GLFW key the game knows.
/// Keys with no GLFW counterpart (volume, media, camera…) return
/// [`GLFW_KEY_UNKNOWN`], and the shell drops them.
pub fn glfw_key(android_keycode: i32) -> i32 {
    const A: i32 = 29;
    const ZERO: i32 = 7;
    const F1: i32 = 131;
    const NUMPAD_0: i32 = 144;
    const DPAD_UP: i32 = 19;
    match android_keycode {
        // Back is the system's back: the game expects Escape there.
        4 => 256,                                             // BACK → ESCAPE
        7..=16 => 48 + (android_keycode - ZERO),              // 0..9
        19..=22 => [265, 264, 263, 262][(android_keycode - DPAD_UP) as usize], // UP DOWN LEFT RIGHT
        23 => 257,                                            // DPAD_CENTER → ENTER
        29..=54 => 65 + (android_keycode - A),                // A..Z
        55 => 44,                                             // COMMA
        56 => 46,                                             // PERIOD
        57 => 342,                                            // ALT_LEFT
        58 => 346,                                            // ALT_RIGHT
        59 => 340,                                            // SHIFT_LEFT
        60 => 344,                                            // SHIFT_RIGHT
        61 => 258,                                            // TAB
        62 => 32,                                             // SPACE
        66 => 257,                                            // ENTER
        67 => 259,                                            // DEL → BACKSPACE
        68 => 96,                                             // GRAVE
        69 => 45,                                             // MINUS
        70 => 61,                                             // EQUALS
        71 => 91,                                             // LEFT_BRACKET
        72 => 93,                                             // RIGHT_BRACKET
        73 => 92,                                             // BACKSLASH
        74 => 59,                                             // SEMICOLON
        75 => 39,                                             // APOSTROPHE
        76 => 47,                                             // SLASH
        78 => 282,                                            // NUM → NUM_LOCK
        81 => 61,                                             // PLUS → EQUAL
        92 => 266,                                            // PAGE_UP
        93 => 267,                                            // PAGE_DOWN
        111 => 256,                                           // ESCAPE
        112 => 261,                                           // FORWARD_DEL → DELETE
        113 => 341,                                           // CTRL_LEFT
        114 => 345,                                           // CTRL_RIGHT
        115 => 280,                                           // CAPS_LOCK
        116 => 281,                                           // SCROLL_LOCK
        117 => 343,                                           // META_LEFT → LEFT_SUPER
        118 => 347,                                           // META_RIGHT → RIGHT_SUPER
        120 => 283,                                           // SYSRQ → PRINT_SCREEN
        121 => 284,                                           // BREAK → PAUSE
        122 => 268,                                           // HOME
        123 => 269,                                           // END
        124 => 260,                                           // INSERT
        131..=142 => 290 + (android_keycode - F1),            // F1..F12
        143 => 282,                                           // NUM_LOCK
        144..=153 => 320 + (android_keycode - NUMPAD_0),      // NUMPAD_0..9
        154 => 331,                                           // NUMPAD_DIVIDE
        155 => 332,                                           // NUMPAD_MULTIPLY
        156 => 333,                                           // NUMPAD_SUBTRACT
        157 => 334,                                           // NUMPAD_ADD
        158 => 330,                                           // NUMPAD_DOT
        159 => 44,                                            // NUMPAD_COMMA → COMMA
        160 => 335,                                           // NUMPAD_ENTER
        161 => 336,                                           // NUMPAD_EQUALS → KP_EQUAL
        _ => GLFW_KEY_UNKNOWN,
    }
}

/// Translate an Android meta-state into GLFW modifier bits.
pub fn glfw_mods(meta_state: i32) -> i32 {
    let mut mods = 0;
    if meta_state & META_SHIFT_ON != 0 {
        mods |= GLFW_MOD_SHIFT;
    }
    if meta_state & META_CTRL_ON != 0 {
        mods |= GLFW_MOD_CONTROL;
    }
    if meta_state & META_ALT_ON != 0 {
        mods |= GLFW_MOD_ALT;
    }
    if meta_state & META_META_ON != 0 {
        mods |= GLFW_MOD_SUPER;
    }
    if meta_state & META_CAPS_LOCK_ON != 0 {
        mods |= GLFW_MOD_CAPS_LOCK;
    }
    if meta_state & META_NUM_LOCK_ON != 0 {
        mods |= GLFW_MOD_NUM_LOCK;
    }
    mods
}

/// A key event from the shell: `action` is 0 (down), 1 (up) or 2 (repeat)
/// as Android reports it.
pub fn key_event(android_keycode: i32, scancode: i32, action: i32, meta_state: i32) -> Option<Event> {
    let key = glfw_key(android_keycode);
    if key == GLFW_KEY_UNKNOWN {
        return None;
    }
    let action = match action {
        0 => GLFW_PRESS,
        1 => GLFW_RELEASE,
        _ => GLFW_REPEAT,
    };
    Some(Event::Key { key, scancode, action, mods: glfw_mods(meta_state) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(x: f32, y: f32) -> Event {
        Event::CursorPos { x: x as f64, y: y as f64 }
    }
    fn click(button: i32) -> Vec<Event> {
        vec![
            Event::MouseButton { button, action: GLFW_PRESS, mods: 0 },
            Event::MouseButton { button, action: GLFW_RELEASE, mods: 0 },
        ]
    }

    #[test]
    fn free_cursor_follows_the_finger_and_a_tap_clicks() {
        let mut t = TouchInput::new(1000.0, 500.0);
        assert_eq!(t.cursor(), (500.0, 250.0));
        assert!(!t.grabbed());
        assert_eq!(t.motion(Motion::Down, 0, 100.0, 50.0, 0), vec![pos(100.0, 50.0)]);
        assert_eq!(t.motion(Motion::Move, 0, 120.0, 60.0, 40), vec![pos(120.0, 60.0)]);
        assert_eq!(t.motion(Motion::Up, 0, 120.0, 60.0, 100), vec![]);
        // The finger moved 22 px (past the slop): no click.
        assert_eq!(t.motion(Motion::Down, 0, 300.0, 300.0, 200), vec![pos(300.0, 300.0)]);
        assert_eq!(t.motion(Motion::Up, 0, 300.0, 300.0, 300), click(GLFW_MOUSE_LEFT));
        // A press held too long is not a tap either.
        assert_eq!(t.motion(Motion::Down, 0, 10.0, 10.0, 400), vec![pos(10.0, 10.0)]);
        assert_eq!(t.motion(Motion::Up, 0, 10.0, 10.0, 400 + 500), vec![]);
    }

    #[test]
    fn grabbed_cursor_moves_by_deltas_and_stays_inside() {
        let mut t = TouchInput::new(100.0, 100.0);
        t.set_grabbed(true);
        assert!(t.grabbed());
        assert_eq!(t.motion(Motion::Down, 0, 50.0, 50.0, 0), vec![]);
        // A 10 px drag right moves the cursor 10 px right from the centre.
        assert_eq!(t.motion(Motion::Move, 0, 60.0, 50.0, 10), vec![pos(60.0, 50.0)]);
        // A huge drag clamps at the edge.
        assert_eq!(t.motion(Motion::Move, 0, 460.0, 50.0, 20), vec![pos(100.0, 50.0)]);
        // Jumping the finger back does not yank the cursor in grab mode.
        assert_eq!(t.motion(Motion::Up, 0, 0.0, 0.0, 30), vec![]);
        assert_eq!(t.motion(Motion::Down, 0, 20.0, 20.0, 40), vec![]);
        assert_eq!(t.cursor(), (100.0, 50.0));
        // The game can re-centre the cursor itself.
        assert_eq!(t.set_cursor(50.0, 50.0), vec![pos(50.0, 50.0)]);
        // A resize keeps the cursor inside the new size.
        t.resize(40.0, 40.0);
        assert_eq!(t.cursor(), (40.0, 40.0));
    }

    #[test]
    fn long_press_is_a_right_click_once() {
        let mut t = TouchInput::new(100.0, 100.0);
        assert_eq!(t.motion(Motion::Down, 0, 50.0, 50.0, 1000), vec![pos(50.0, 50.0)]);
        assert_eq!(t.motion(Motion::Tick, 0, 50.0, 50.0, 1000 + 300), vec![]);
        assert_eq!(t.motion(Motion::Tick, 0, 50.0, 50.0, 1000 + 450), click(GLFW_MOUSE_RIGHT));
        // Not again, and the release is not a tap.
        assert_eq!(t.motion(Motion::Tick, 0, 50.0, 50.0, 1000 + 900), vec![]);
        assert_eq!(t.motion(Motion::Up, 0, 50.0, 50.0, 1000 + 950), vec![]);
        // Moving past the slop before the threshold cancels the long press.
        assert_eq!(t.motion(Motion::Down, 0, 50.0, 50.0, 2000), vec![pos(50.0, 50.0)]);
        assert_eq!(t.motion(Motion::Move, 0, 70.0, 50.0, 2010), vec![pos(70.0, 50.0)]);
        assert_eq!(t.motion(Motion::Tick, 0, 70.0, 50.0, 2000 + 500), vec![]);
        assert_eq!(t.motion(Motion::Up, 0, 70.0, 50.0, 2000 + 520), vec![]);
    }

    #[test]
    fn two_fingers_scroll_and_cancel_the_tap() {
        let mut t = TouchInput::new(1000.0, 1000.0);
        assert_eq!(t.motion(Motion::Down, 0, 500.0, 500.0, 0), vec![pos(500.0, 500.0)]);
        // Second finger lands: no events, the tap is cancelled.
        assert_eq!(t.motion(Motion::Down, 1, 600.0, 500.0, 10), vec![]);
        // Dragging the second finger up 96 px scrolls down two units.
        assert_eq!(t.motion(Motion::Move, 1, 600.0, 404.0, 20), vec![Event::Scroll { dx: 0.0, dy: 2.0 }]);
        assert_eq!(t.motion(Motion::Move, 1, 648.0, 404.0, 30), vec![Event::Scroll { dx: 1.0, dy: 0.0 }]);
        assert_eq!(t.motion(Motion::Up, 1, 648.0, 404.0, 40), vec![]);
        // The first finger lifting is not a tap any more.
        assert_eq!(t.motion(Motion::Up, 0, 500.0, 500.0, 50), vec![]);
        // Cancel clears everything.
        assert_eq!(t.motion(Motion::Down, 0, 10.0, 10.0, 60), vec![pos(10.0, 10.0)]);
        assert_eq!(t.motion(Motion::Cancel, 0, 10.0, 10.0, 70), vec![]);
        assert_eq!(t.motion(Motion::Up, 0, 10.0, 10.0, 80), vec![]);
    }

    #[test]
    fn peripherals_pass_through() {
        let mut t = TouchInput::new(10.0, 10.0);
        assert_eq!(
            t.mouse_button(GLFW_MOUSE_MIDDLE, GLFW_PRESS, GLFW_MOD_SHIFT),
            vec![Event::MouseButton { button: 2, action: 1, mods: 1 }]
        );
        assert_eq!(t.wheel(0.0, -1.0), vec![Event::Scroll { dx: 0.0, dy: -1.0 }]);
        // A real mouse moves the cursor absolutely, even when grabbed.
        t.set_grabbed(true);
        assert_eq!(t.hover(3.0, 4.0), vec![pos(3.0, 4.0)]);
        assert_eq!(t.hover(99.0, 99.0), vec![pos(10.0, 10.0)]);
        let cfg = GestureConfig { tap_ms: 1, long_press_ms: 2, slop_px: 3.0, scroll_px_per_unit: 4.0 };
        assert_eq!(TouchInput::new(1.0, 1.0).with_config(cfg).config, cfg);
    }

    #[test]
    fn android_keycodes_map_to_glfw_keys() {
        assert_eq!(glfw_key(29), 65); // A
        assert_eq!(glfw_key(54), 90); // Z
        assert_eq!(glfw_key(7), 48); // 0
        assert_eq!(glfw_key(16), 57); // 9
        assert_eq!(glfw_key(19), 265); // DPAD_UP → UP
        assert_eq!(glfw_key(20), 264); // DPAD_DOWN → DOWN
        assert_eq!(glfw_key(21), 263); // DPAD_LEFT → LEFT
        assert_eq!(glfw_key(22), 262); // DPAD_RIGHT → RIGHT
        assert_eq!(glfw_key(4), 256); // BACK → ESCAPE
        assert_eq!(glfw_key(111), 256); // ESCAPE
        assert_eq!(glfw_key(62), 32); // SPACE
        assert_eq!(glfw_key(66), 257); // ENTER
        assert_eq!(glfw_key(160), 335); // NUMPAD_ENTER
        assert_eq!(glfw_key(67), 259); // BACKSPACE
        assert_eq!(glfw_key(112), 261); // DELETE
        assert_eq!(glfw_key(61), 258); // TAB
        assert_eq!(glfw_key(59), 340); // LEFT_SHIFT
        assert_eq!(glfw_key(60), 344); // RIGHT_SHIFT
        assert_eq!(glfw_key(113), 341); // LEFT_CONTROL
        assert_eq!(glfw_key(114), 345); // RIGHT_CONTROL
        assert_eq!(glfw_key(57), 342); // LEFT_ALT
        assert_eq!(glfw_key(58), 346); // RIGHT_ALT
        assert_eq!(glfw_key(115), 280); // CAPS_LOCK
        assert_eq!(glfw_key(143), 282); // NUM_LOCK
        assert_eq!(glfw_key(131), 290); // F1
        assert_eq!(glfw_key(142), 301); // F12
        assert_eq!(glfw_key(144), 320); // NUMPAD_0
        assert_eq!(glfw_key(153), 329); // NUMPAD_9
        assert_eq!(glfw_key(154), 331); // NUMPAD_DIVIDE
        assert_eq!(glfw_key(157), 334); // NUMPAD_ADD
        assert_eq!(glfw_key(122), 268); // HOME
        assert_eq!(glfw_key(123), 269); // END
        assert_eq!(glfw_key(92), 266); // PAGE_UP
        assert_eq!(glfw_key(93), 267); // PAGE_DOWN
        assert_eq!(glfw_key(69), 45); // MINUS
        assert_eq!(glfw_key(76), 47); // SLASH
        // Keys the game has no use for.
        assert_eq!(glfw_key(24), GLFW_KEY_UNKNOWN); // VOLUME_UP
        assert_eq!(glfw_key(25), GLFW_KEY_UNKNOWN); // VOLUME_DOWN
        assert_eq!(gtk_key_guard(0), GLFW_KEY_UNKNOWN);
    }

    fn gtk_key_guard(code: i32) -> i32 {
        glfw_key(code)
    }

    #[test]
    fn key_events_carry_actions_and_modifiers() {
        assert_eq!(
            key_event(29, 30, 0, 0),
            Some(Event::Key { key: 65, scancode: 30, action: GLFW_PRESS, mods: 0 })
        );
        assert_eq!(
            key_event(29, 30, 1, META_SHIFT_ON | META_CTRL_ON),
            Some(Event::Key { key: 65, scancode: 30, action: GLFW_RELEASE, mods: GLFW_MOD_SHIFT | GLFW_MOD_CONTROL })
        );
        assert_eq!(
            key_event(29, 30, 2, META_ALT_ON | META_META_ON | META_CAPS_LOCK_ON | META_NUM_LOCK_ON),
            Some(Event::Key {
                key: 65,
                scancode: 30,
                action: GLFW_REPEAT,
                mods: GLFW_MOD_ALT | GLFW_MOD_SUPER | GLFW_MOD_CAPS_LOCK | GLFW_MOD_NUM_LOCK
            })
        );
        assert_eq!(key_event(24, 0, 0, 0), None);
        assert_eq!(glfw_mods(0), 0);
    }
}
