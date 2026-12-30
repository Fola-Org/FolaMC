//! The input queue and the callback slots.
//!
//! Android hands the shell touch and key events on its UI thread; the
//! game drains events on its own thread, once per frame, through the
//! event pump. Between them sits [`EventQueue`]: a lock-protected queue
//! with a condition variable so the game can *wait* for input instead of
//! polling (`gwWaitEvents`).
//!
//! The game registers C callbacks (LWJGL closures) for each event kind;
//! [`Callbacks`] keeps one slot per kind and hands them the events in the
//! order they arrived.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// The handle the game knows its window by (the value `CreateContext`
/// returned). It is passed back to every callback as the `GLFWwindow*`.
pub type WindowHandle = i64;

/// One input event, in the shape GLFW delivers it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    CursorPos { x: f64, y: f64 },
    CursorEnter { entered: bool },
    MouseButton { button: i32, action: i32, mods: i32 },
    Scroll { dx: f64, dy: f64 },
    Key { key: i32, scancode: i32, action: i32, mods: i32 },
    Char { codepoint: u32 },
    CharMods { codepoint: u32, mods: i32 },
    /// The window's pixel size changed (a rotation, a new surface).
    WindowSize { width: i32, height: i32 },
}

/// The lock-protected queue shared by the two threads.
#[derive(Default)]
pub struct EventQueue {
    events: Mutex<VecDeque<Event>>,
    ready: Condvar,
    /// Set by `gwStopEventWait`: the game is shutting down, stop waiting.
    stop_waiting: AtomicBool,
}

impl EventQueue {
    pub fn new() -> EventQueue {
        EventQueue::default()
    }

    /// Queue `event` and wake a waiting game thread.
    pub fn push(&self, event: Event) {
        let mut events = self.events.lock().unwrap_or_else(|p| p.into_inner());
        events.push_back(event);
        drop(events);
        self.ready.notify_all();
    }

    /// Take everything queued, oldest first.
    pub fn drain(&self) -> Vec<Event> {
        let mut events = self.events.lock().unwrap_or_else(|p| p.into_inner());
        events.drain(..).collect()
    }

    /// Number of queued events.
    pub fn len(&self) -> usize {
        self.events.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Block until an event arrives, `timeout` passes, or waiting is
    /// stopped. Returns true when there is something to drain (the
    /// caller then pumps), false on a timeout or a stop.
    pub fn wait(&self, timeout: Option<Duration>) -> bool {
        let mut events = self.events.lock().unwrap_or_else(|p| p.into_inner());
        let deadline = timeout.map(|t| std::time::Instant::now() + t);
        loop {
            if self.stop_waiting.load(Ordering::Acquire) {
                return false;
            }
            if !events.is_empty() {
                return true;
            }
            match deadline {
                Some(d) => {
                    let now = std::time::Instant::now();
                    if now >= d {
                        return false;
                    }
                    let (guard, _) = self
                        .ready
                        .wait_timeout(events, d - now)
                        .unwrap_or_else(|p| p.into_inner());
                    events = guard;
                }
                None => {
                    events = self.ready.wait(events).unwrap_or_else(|p| p.into_inner());
                }
            }
        }
    }

    /// Wake the waiting thread for good (the game is exiting its loop).
    pub fn stop_waiting(&self) {
        self.stop_waiting.store(true, Ordering::Release);
        self.ready.notify_all();
    }

    /// Let the game wait again (a new event loop).
    pub fn reset_waiting(&self) {
        self.stop_waiting.store(false, Ordering::Release);
    }

    /// Wake the waiting thread once without queueing an event (the
    /// game's `glfwPostEmptyEvent`).
    pub fn post_empty(&self) {
        self.ready.notify_all();
    }
}

// ---------------------------------------------------------------------------
// Callback slots
// ---------------------------------------------------------------------------

/// The C signatures of the GLFW callbacks the game registers. Each is
/// called with the window handle as the `GLFWwindow*`.
pub type KeyCallback = unsafe extern "C" fn(WindowHandle, i32, i32, i32, i32);
pub type CharCallback = unsafe extern "C" fn(WindowHandle, u32);
pub type CharModsCallback = unsafe extern "C" fn(WindowHandle, u32, i32);
pub type CursorEnterCallback = unsafe extern "C" fn(WindowHandle, i32);
pub type CursorPosCallback = unsafe extern "C" fn(WindowHandle, f64, f64);
pub type MouseButtonCallback = unsafe extern "C" fn(WindowHandle, i32, i32, i32);
pub type ScrollCallback = unsafe extern "C" fn(WindowHandle, f64, f64);

/// The seven callbacks the component registers through its natives.
/// Empty slots (0) mean the game has no interest in that event.
#[derive(Default)]
pub struct Callbacks {
    key: AtomicUsize,
    char: AtomicUsize,
    char_mods: AtomicUsize,
    cursor_enter: AtomicUsize,
    cursor_pos: AtomicUsize,
    mouse_button: AtomicUsize,
    scroll: AtomicUsize,
}

macro_rules! slot {
    ($field:ident, $ty:ty, $set:ident) => {
        /// Register a callback address (0 clears) and return the previous one.
        pub fn $set(&self, callback: usize) -> usize {
            self.$field.swap(callback, Ordering::AcqRel)
        }

        fn $field(&self) -> Option<$ty> {
            let p = self.$field.load(Ordering::Acquire);
            if p == 0 {
                None
            } else {
                // SAFETY: the address is the one the game registered for
                // this exact callback kind.
                Some(unsafe { std::mem::transmute::<usize, $ty>(p) })
            }
        }
    };
}

impl Callbacks {
    slot!(key, KeyCallback, set_key);
    slot!(char, CharCallback, set_char);
    slot!(char_mods, CharModsCallback, set_char_mods);
    slot!(cursor_enter, CursorEnterCallback, set_cursor_enter);
    slot!(cursor_pos, CursorPosCallback, set_cursor_pos);
    slot!(mouse_button, MouseButtonCallback, set_mouse_button);
    slot!(scroll, ScrollCallback, set_scroll);

    /// Deliver every event to the registered callbacks, in order, on the
    /// calling (game) thread. Events with no callback are dropped.
    ///
    /// # Safety
    /// The callbacks are the game's own closures: they must be callable
    /// on the current thread (a thread attached to the game's VM).
    pub unsafe fn dispatch(&self, window: WindowHandle, events: &[Event]) {
        for event in events {
            match *event {
                Event::CursorPos { x, y } => {
                    if let Some(cb) = self.cursor_pos() {
                        cb(window, x, y);
                    }
                }
                Event::CursorEnter { entered } => {
                    if let Some(cb) = self.cursor_enter() {
                        cb(window, entered as i32);
                    }
                }
                Event::MouseButton { button, action, mods } => {
                    if let Some(cb) = self.mouse_button() {
                        cb(window, button, action, mods);
                    }
                }
                Event::Scroll { dx, dy } => {
                    if let Some(cb) = self.scroll() {
                        cb(window, dx, dy);
                    }
                }
                Event::Key { key, scancode, action, mods } => {
                    if let Some(cb) = self.key() {
                        cb(window, key, scancode, action, mods);
                    }
                }
                Event::Char { codepoint } => {
                    if let Some(cb) = self.char() {
                        cb(window, codepoint);
                    }
                }
                Event::CharMods { codepoint, mods } => {
                    if let Some(cb) = self.char_mods() {
                        cb(window, codepoint, mods);
                    }
                }
                // Window sizes are the host's own bookkeeping, delivered
                // by the host function layer, not through a callback.
                Event::WindowSize { .. } => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::mpsc;

    #[test]
    fn queue_preserves_order_and_wakes_a_waiter() {
        let queue = EventQueue::new();
        queue.push(Event::Char { codepoint: 65 });
        queue.push(Event::Key { key: 1, scancode: 0, action: 1, mods: 0 });
        assert_eq!(queue.len(), 2);
        assert!(queue.wait(Some(Duration::from_millis(1))));
        let drained = queue.drain();
        assert_eq!(drained[0], Event::Char { codepoint: 65 });
        assert_eq!(drained[1], Event::Key { key: 1, scancode: 0, action: 1, mods: 0 });
        assert!(queue.is_empty());

        // A waiter blocks until a push arrives from another thread.
        let (tx, rx) = mpsc::channel();
        let queue = std::sync::Arc::new(EventQueue::new());
        let waiter_queue = queue.clone();
        std::thread::spawn(move || {
            let arrived = waiter_queue.wait(Some(Duration::from_secs(5)));
            tx.send(arrived).unwrap();
        });
        std::thread::sleep(Duration::from_millis(50));
        queue.push(Event::Scroll { dx: 0.0, dy: 1.0 });
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap());
        assert_eq!(queue.drain(), vec![Event::Scroll { dx: 0.0, dy: 1.0 }]);
    }

    #[test]
    fn wait_times_out_and_stop_wins() {
        let queue = EventQueue::new();
        let start = std::time::Instant::now();
        assert!(!queue.wait(Some(Duration::from_millis(80))));
        assert!(start.elapsed() >= Duration::from_millis(70));
        assert!(!queue.wait(Some(Duration::from_millis(0))));
        // Stop: a waiter returns false immediately, even when an event
        // is queued; reset restores normal waiting.
        queue.stop_waiting();
        queue.push(Event::Char { codepoint: 1 });
        assert!(!queue.wait(Some(Duration::from_millis(10))));
        queue.reset_waiting();
        assert!(queue.wait(Some(Duration::from_millis(10))));
        // An empty post wakes a waiter without delivering an event.
        let queue2 = std::sync::Arc::new(EventQueue::new());
        let q2 = queue2.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || tx.send(q2.wait(None)).unwrap());
        std::thread::sleep(Duration::from_millis(50));
        queue2.post_empty();
        // Still nothing queued: the waiter goes back to sleep, so this
        // channel must NOT have reported true.
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        queue2.stop_waiting();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(false));
    }

    thread_local! {
        static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    unsafe extern "C" fn on_key(_w: WindowHandle, key: i32, _s: i32, action: i32, _m: i32) {
        SEEN.with(|s| s.borrow_mut().push(format!("key {key} {action}")));
    }
    unsafe extern "C" fn on_char(_w: WindowHandle, codepoint: u32) {
        SEEN.with(|s| s.borrow_mut().push(format!("char {codepoint}")));
    }
    unsafe extern "C" fn on_pos(_w: WindowHandle, x: f64, y: f64) {
        SEEN.with(|s| s.borrow_mut().push(format!("pos {x} {y}")));
    }
    unsafe extern "C" fn on_button(_w: WindowHandle, button: i32, action: i32, _m: i32) {
        SEEN.with(|s| s.borrow_mut().push(format!("button {button} {action}")));
    }
    unsafe extern "C" fn on_scroll(_w: WindowHandle, dx: f64, dy: f64) {
        SEEN.with(|s| s.borrow_mut().push(format!("scroll {dx} {dy}")));
    }
    unsafe extern "C" fn on_enter(_w: WindowHandle, entered: i32) {
        SEEN.with(|s| s.borrow_mut().push(format!("enter {entered}")));
    }
    unsafe extern "C" fn on_char_mods(_w: WindowHandle, codepoint: u32, mods: i32) {
        SEEN.with(|s| s.borrow_mut().push(format!("charmods {codepoint} {mods}")));
    }

    #[test]
    fn dispatch_calls_the_registered_callbacks_in_order() {
        SEEN.with(|s| s.borrow_mut().clear());
        let callbacks = Callbacks::default();
        assert_eq!(callbacks.set_key(on_key as KeyCallback as usize), 0);
        assert_eq!(callbacks.set_char(on_char as CharCallback as usize), 0);
        assert_eq!(callbacks.set_cursor_pos(on_pos as CursorPosCallback as usize), 0);
        assert_eq!(callbacks.set_mouse_button(on_button as MouseButtonCallback as usize), 0);
        assert_eq!(callbacks.set_scroll(on_scroll as ScrollCallback as usize), 0);
        assert_eq!(callbacks.set_cursor_enter(on_enter as CursorEnterCallback as usize), 0);
        assert_eq!(callbacks.set_char_mods(on_char_mods as CharModsCallback as usize), 0);
        // Registering again returns the previous address.
        assert_eq!(callbacks.set_key(on_key as KeyCallback as usize), on_key as KeyCallback as usize);

        let events = [
            Event::Key { key: 65, scancode: 30, action: 1, mods: 0 },
            Event::Char { codepoint: 97 },
            Event::CharMods { codepoint: 97, mods: 0 },
            Event::CursorPos { x: 1.5, y: 2.5 },
            Event::CursorEnter { entered: true },
            Event::MouseButton { button: 0, action: 0, mods: 0 },
            Event::Scroll { dx: 0.0, dy: -1.0 },
            Event::WindowSize { width: 10, height: 20 },
        ];
        // SAFETY: the test callbacks are plain functions.
        unsafe { callbacks.dispatch(7, &events) };
        let seen = SEEN.with(|s| s.borrow().clone());
        assert_eq!(
            seen,
            vec![
                "key 65 1",
                "char 97",
                "charmods 97 0",
                "pos 1.5 2.5",
                "enter 1",
                "button 0 0",
                "scroll 0 -1",
            ]
        );

        // Clearing a slot drops that event kind.
        callbacks.set_char(0);
        SEEN.with(|s| s.borrow_mut().clear());
        // SAFETY: as above.
        unsafe { callbacks.dispatch(7, &[Event::Char { codepoint: 1 }, Event::Key { key: 2, scancode: 0, action: 0, mods: 0 }]) };
        assert_eq!(SEEN.with(|s| s.borrow().clone()), vec!["key 2 0"]);
    }
}
