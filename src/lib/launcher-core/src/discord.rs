//! Discord Rich Presence over the local Discord IPC socket.
//!
//! When enabled, the launcher shows up on the user's Discord profile as a
//! "Playing …" card: the current screen as the details line, the section as
//! the state line, the launcher art as the large image, elapsed time since
//! the launcher started and a button linking to the FolaMC Discord.
//!
//! How it works: every Discord desktop client exposes a local IPC endpoint —
//! a named pipe on Windows (`\\.\pipe\discord-ipc-0` … `discord-ipc-9`) and a
//! Unix socket on Linux/macOS (`$XDG_RUNTIME_DIR/discord-ipc-0` …, plus the
//! Flatpak/Snap sandbox folders). Frames are
//! `[opcode: u32 LE][length: u32 LE][JSON payload]`:
//!
//! * op 0 `HANDSHAKE` — `{"v": 1, "client_id": "…"}`, once per connection
//! * op 1 `FRAME`     — commands (`SET_ACTIVITY`) and Discord's replies/events
//! * op 2 `CLOSE`     — Discord is closing the connection (code + message)
//! * op 3 `PING` / op 4 `PONG` — keep-alive, echoed back verbatim
//!
//! The Discord *application* (created at
//! <https://discord.com/developers/applications>) supplies the "Playing …"
//! title and owns the art assets. Its **Application ID** is the handshake
//! `client_id`: FolaMC ships with its built-in application ID in
//! [`DEFAULT_CLIENT_ID`], which Settings ▸ Advanced features or the
//! `FOLAMC_DISCORD_CLIENT_ID` environment variable can override. The large
//! image is [`LARGE_IMAGE_URL`] — the logo committed at
//! `assets/drp_logo.png`, which Discord's media proxy fetches from its public
//! GitHub raw URL (no uploaded application asset needed).
//!
//! Only the Discord **desktop** app exposes IPC (the browser client does
//! not). When Discord is not running the worker retries quietly with backoff
//! while the setting stays enabled; disabling the setting clears the activity
//! immediately. All IPC runs on a background thread so the UI never blocks.

use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// Discord application ID used when neither Settings ▸ Advanced features nor
/// `FOLAMC_DISCORD_CLIENT_ID` provides one: FolaMC's built-in application.
/// The Settings field starts empty, so the built-in ID is never displayed in
/// the UI; supplying one there (or via the env var) overrides it.
pub const DEFAULT_CLIENT_ID: &str = "1583512528133300356";

/// Environment override for the Application ID (useful for development).
pub const CLIENT_ID_ENV: &str = "FOLAMC_DISCORD_CLIENT_ID";

/// Rich Presence large image: the FolaMC logo at `assets/drp_logo.png`,
/// loaded from its public GitHub raw URL. Discord's media proxy accepts
/// external image URLs directly in `assets.large_image`, so the card shows
/// the logo without uploading it in the Discord developer portal. Keep that
/// file committed and pushed on `main` (or point this at the new URL).
pub const LARGE_IMAGE_URL: &str =
    "https://raw.githubusercontent.com/Fola-Org/FolaMC/main/assets/drp_logo.png";
const LARGE_IMAGE_TEXT: &str = "FolaMC Launcher";
const DISCORD_BUTTON_LABEL: &str = "Join the FolaMC Discord";
const DISCORD_BUTTON_URL: &str = "https://discord.gg/VKNT9GPxPr";

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

/// Discord text fields (`details`, `state`, button labels) cap at 128 bytes.
const MAX_TEXT_BYTES: usize = 128;
/// Refuse absurd incoming frames instead of allocating unbounded memory.
const MAX_FRAME_BYTES: usize = 1 << 20;

const CONNECT_BACKOFF_START: Duration = Duration::from_secs(2);
const CONNECT_BACKOFF_MAX: Duration = Duration::from_secs(30);
/// How often a live connection checks Discord's replies for PING/CLOSE.
const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(100);

// ─── Activity ──────────────────────────────────────────────────────────────

/// One Rich Presence card: the two lines of text the launcher controls (the
/// "Playing …" title comes from the Discord application owning the client ID).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub details: String,
    pub state: Option<String>,
}

impl Activity {
    pub fn new(details: impl Into<String>, state: Option<String>) -> Self {
        Self {
            details: details.into(),
            state,
        }
    }

    /// First screen: the login view (also shown during the splash).
    pub fn login() -> Self {
        Self::new("At the login screen", Some("Getting ready to play".into()))
    }

    /// Engine picker (Java Edition / Rust engine).
    pub fn mode_select() -> Self {
        Self::new(
            "Choosing an engine",
            Some("Java Edition · Rust engine".into()),
        )
    }

    /// Java client Home tab.
    pub fn home() -> Self {
        Self::new("In the launcher", Some("Home".into()))
    }

    /// Discover tab, e.g. ("Modpacks", "Modrinth").
    pub fn discover(tab: &str, source: &str) -> Self {
        Self::new(
            format!("Browsing {tab}"),
            Some(format!("Discover · {source}")),
        )
    }

    /// Skins tab.
    pub fn skins() -> Self {
        Self::new("Customizing their skin", Some("Skins".into()))
    }

    /// Gallery tab (placeholder page today).
    pub fn gallery() -> Self {
        Self::new("Viewing the Gallery", Some("Screenshots & clips".into()))
    }

    /// Servers tab (placeholder page today).
    pub fn servers() -> Self {
        Self::new("Browsing Servers", Some("Saved servers".into()))
    }

    /// Settings page open on `section` (its nav label).
    pub fn settings(section: &str) -> Self {
        Self::new("Tweaking settings", Some(format!("Settings · {section}")))
    }

    /// Instances tab (the tile grid with groups).
    pub fn instances() -> Self {
        Self::new("Managing instances", Some("Instances".into()))
    }
}

// ─── Public API (thread-safe, never blocks) ────────────────────────────────

/// The client ID to hand to Discord for the persisted Settings value: the
/// trimmed non-empty setting, else `FOLAMC_DISCORD_CLIENT_ID`, else
/// [`DEFAULT_CLIENT_ID`].
pub fn resolve_client_id(setting: &str) -> String {
    let setting = setting.trim();
    if !setting.is_empty() {
        return setting.to_string();
    }
    if let Ok(env) = std::env::var(CLIENT_ID_ENV) {
        let env = env.trim();
        if !env.is_empty() {
            return env.to_string();
        }
    }
    DEFAULT_CLIENT_ID.trim().to_string()
}

/// Apply the persisted Settings at startup: enable/disable the presence and
/// set the Discord application ID.
pub fn configure(enabled: bool, client_id_setting: &str) {
    send(Command::Configure {
        enabled,
        client_id: resolve_client_id(client_id_setting),
    });
}

/// Turn Rich Presence on/off live (Settings ▸ Advanced features switch).
/// Turning it off clears the activity on Discord right away.
pub fn set_enabled(enabled: bool) {
    send(Command::SetEnabled(enabled));
}

/// Change the Discord application ID live (reconnects with a new handshake).
pub fn set_client_id(client_id_setting: &str) {
    send(Command::SetClientId(resolve_client_id(client_id_setting)));
}

/// Publish the screen the user is on. Cheap: the worker coalesces updates.
pub fn set_activity(activity: Activity) {
    send(Command::SetActivity(activity));
}

/// Clear the activity and stop the worker (called when the launcher exits).
pub fn shutdown() {
    send(Command::Shutdown);
}

enum Command {
    Configure { enabled: bool, client_id: String },
    SetEnabled(bool),
    SetClientId(String),
    SetActivity(Activity),
    Shutdown,
}

struct Global {
    tx: Sender<Command>,
}

fn global() -> &'static Global {
    static GLOBAL: OnceLock<Global> = OnceLock::new();
    GLOBAL.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("discord-presence".into())
            .spawn(move || worker_loop(rx));
        if let Err(err) = spawned {
            tracing::warn!("Could not start the Discord Rich Presence worker: {err}");
        }
        Global { tx }
    })
}

fn send(cmd: Command) {
    // A failed send only means the worker thread already stopped.
    let _ = global().tx.send(cmd);
}

// ─── Worker ────────────────────────────────────────────────────────────────

/// Platform IPC stream: a named-pipe handle on Windows, a Unix socket
/// elsewhere. Both support `try_clone()` so the reader can block on its own
/// handle while the worker keeps writing.
#[cfg(windows)]
type IpcStream = std::fs::File;
#[cfg(unix)]
type IpcStream = std::os::unix::net::UnixStream;

#[derive(Debug)]
enum ConnEvent {
    /// An op-1 frame from Discord (DISPATCH READY, ERROR, …).
    Frame(Value),
    /// An op-3 PING; the payload must be echoed back in an op-4 PONG.
    Ping(Vec<u8>),
    /// Discord closed the pipe or the reader hit an I/O error.
    Closed(String),
}

struct Connection {
    writer: IpcStream,
    events: Receiver<ConnEvent>,
}

struct Worker {
    enabled: bool,
    client_id: String,
    activity: Option<Activity>,
    conn: Option<Connection>,
    /// Push `activity` (or a clear when disabled) on the next tick.
    push_activity: bool,
    next_connect: Instant,
    backoff: Duration,
    warned_not_configured: bool,
    warned_not_running: bool,
}

fn worker_loop(rx: Receiver<Command>) {
    let mut worker = Worker {
        enabled: false,
        client_id: String::new(),
        activity: None,
        conn: None,
        push_activity: false,
        next_connect: Instant::now(),
        backoff: CONNECT_BACKOFF_START,
        warned_not_configured: false,
        warned_not_running: false,
    };

    loop {
        // 1. Sleep until a command arrives or time-based upkeep is due:
        //    polling the live connection for Discord events, or waiting for
        //    the next reconnect attempt. Fully idle when disabled.
        let first = match worker.wait_duration() {
            Some(timeout) => match rx.recv_timeout(timeout) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => break,
            },
        };
        if let Some(cmd) = first {
            if worker.handle(cmd) {
                break;
            }
            // Coalesce every other command already queued before doing I/O.
            loop {
                match rx.try_recv() {
                    Ok(cmd) => {
                        if worker.handle(cmd) {
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
        }

        // 2. Handle Discord events, connect/retry as needed, push changes.
        worker.tick();
    }
}

impl Worker {
    /// How long the worker may sleep before its next upkeep step.
    fn wait_duration(&self) -> Option<Duration> {
        if self.conn.is_some() {
            return Some(EVENT_POLL_INTERVAL);
        }
        if self.enabled && !self.client_id.is_empty() {
            return Some(self.next_connect.saturating_duration_since(Instant::now()));
        }
        // Disabled or unconfigured: block until a command wakes us.
        None
    }

    /// Apply one command. Returns `true` when the worker should exit.
    fn handle(&mut self, cmd: Command) -> bool {
        match cmd {
            Command::Configure { enabled, client_id } => {
                self.set_enabled(enabled);
                self.set_client_id(client_id);
                false
            }
            Command::SetEnabled(on) => {
                self.set_enabled(on);
                false
            }
            Command::SetClientId(id) => {
                self.set_client_id(id);
                false
            }
            Command::SetActivity(activity) => {
                self.activity = Some(activity);
                self.push_activity = true;
                false
            }
            Command::Shutdown => {
                if self.conn.is_some() {
                    let _ = self.write_activity(None);
                }
                true
            }
        }
    }

    fn set_enabled(&mut self, on: bool) {
        if self.enabled == on {
            return;
        }
        self.enabled = on;
        if on {
            self.next_connect = Instant::now();
            self.backoff = CONNECT_BACKOFF_START;
            self.warned_not_running = false;
            self.push_activity = true;
        } else {
            // Clear on a live pipe right away. The pipe itself stays open so
            // flipping the switch back on is instant (no new handshake).
            if self.conn.is_some() {
                if let Err(err) = self.write_activity(None) {
                    tracing::debug!("Discord Rich Presence clear failed: {err}");
                    self.conn = None;
                }
            }
            self.push_activity = false;
        }
    }

    fn set_client_id(&mut self, id: String) {
        if self.client_id == id {
            return;
        }
        self.client_id = id;
        // A new application ID needs a fresh handshake. Dropping the pipe
        // also clears whatever the previous application showed.
        self.conn = None;
        self.next_connect = Instant::now();
        self.backoff = CONNECT_BACKOFF_START;
        self.warned_not_configured = false;
        self.warned_not_running = false;
        self.push_activity = true;
    }

    fn schedule_reconnect(&mut self) {
        self.next_connect = Instant::now() + self.backoff;
        self.backoff = (self.backoff * 2).min(CONNECT_BACKOFF_MAX);
    }

    /// One upkeep step: drain Discord events, (re)connect, push the activity.
    fn tick(&mut self) {
        // 1. Read whatever Discord sent on the live pipe: replies, PINGs and
        //    close notifications. A failed PONG means the pipe is dead.
        let mut broken: Option<String> = None;
        if let Some(conn) = self.conn.as_mut() {
            loop {
                match conn.events.try_recv() {
                    Ok(ConnEvent::Frame(value)) => log_frame(&value),
                    Ok(ConnEvent::Ping(payload)) => {
                        if let Err(err) = write_frame(&mut conn.writer, OP_PONG, &payload) {
                            broken = Some(format!("PONG failed: {err}"));
                            break;
                        }
                    }
                    Ok(ConnEvent::Closed(reason)) => {
                        broken = Some(reason);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        broken = Some("reader stopped".into());
                        break;
                    }
                }
            }
        }
        if let Some(reason) = broken {
            tracing::debug!("Discord Rich Presence connection closed: {reason}");
            self.conn = None;
            self.push_activity = true;
            self.schedule_reconnect();
        }

        // 2. Disabled: stay off the wire entirely.
        if !self.enabled {
            self.push_activity = false;
            return;
        }

        // 3. No application ID yet: idle until one is configured.
        if self.client_id.is_empty() {
            if !self.warned_not_configured {
                tracing::debug!(
                    "Discord Rich Presence is on but no Discord application ID is configured"
                );
                self.warned_not_configured = true;
            }
            return;
        }

        // 4. Connect when due: first enable, after a close, or once Discord
        //    has been started. Failures back off up to CONNECT_BACKOFF_MAX.
        if self.conn.is_none() {
            if Instant::now() < self.next_connect {
                return;
            }
            match open_connection(&self.client_id) {
                Ok(conn) => {
                    self.conn = Some(conn);
                    self.backoff = CONNECT_BACKOFF_START;
                    self.warned_not_running = false;
                    self.push_activity = true;
                    tracing::info!("Discord Rich Presence connected");
                }
                Err(err) => {
                    if !self.warned_not_running {
                        tracing::debug!(
                            "Discord Rich Presence waiting for the Discord desktop app: {err}"
                        );
                        self.warned_not_running = true;
                    }
                    self.schedule_reconnect();
                    return;
                }
            }
        }

        // 5. Push the current activity (or a clear) when it changed or the
        //    pipe was just (re)opened.
        if self.push_activity {
            self.push_activity = false;
            let activity = self.activity.clone();
            if let Err(err) = self.write_activity(activity.as_ref()) {
                tracing::debug!("Discord Rich Presence update failed: {err}");
                self.conn = None;
                self.push_activity = true;
                self.schedule_reconnect();
            }
        }
    }

    /// Send `SET_ACTIVITY` (`None` clears the card) on the live pipe.
    fn write_activity(&mut self, activity: Option<&Activity>) -> io::Result<()> {
        let Some(conn) = self.conn.as_mut() else {
            return Ok(());
        };
        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": std::process::id(),
                "activity": activity.map(activity_json).unwrap_or(Value::Null),
            },
            "nonce": uuid::Uuid::new_v4().to_string(),
        });
        write_frame(&mut conn.writer, OP_FRAME, payload.to_string().as_bytes())
    }
}

/// Connect to Discord's IPC endpoint and perform the handshake. The returned
/// connection already has a reader thread draining Discord's replies.
fn open_connection(client_id: &str) -> io::Result<Connection> {
    let mut writer = connect_ipc()?;
    let handshake = json!({ "v": 1, "client_id": client_id });
    write_frame(&mut writer, OP_HANDSHAKE, handshake.to_string().as_bytes())?;
    let reader = writer.try_clone()?;
    let (events_tx, events_rx) = mpsc::channel::<ConnEvent>();
    std::thread::Builder::new()
        .name("discord-presence-reader".into())
        .spawn(move || reader_loop(reader, events_tx))?;
    Ok(Connection {
        writer,
        events: events_rx,
    })
}

/// Hand one decoded frame from Discord to the worker. Returns `false` when
/// the connection is over (CLOSE received).
fn dispatch_frame(opcode: u32, payload: Vec<u8>, tx: &Sender<ConnEvent>) -> bool {
    match opcode {
        OP_FRAME => {
            let value = serde_json::from_slice::<Value>(&payload).unwrap_or(Value::Null);
            tx.send(ConnEvent::Frame(value)).is_ok()
        }
        OP_PING => tx.send(ConnEvent::Ping(payload)).is_ok(),
        OP_CLOSE => {
            let detail = serde_json::from_slice::<Value>(&payload)
                .ok()
                .map(|value| {
                    let code = value.get("code").and_then(Value::as_i64).unwrap_or(0);
                    let message = value
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("closed by Discord");
                    format!("Discord closed the connection ({code}: {message})")
                })
                .unwrap_or_else(|| "Discord closed the connection".into());
            let _ = tx.send(ConnEvent::Closed(detail));
            false
        }
        _ => true,
    }
}

/// Unix sockets are full duplex: block in `read_frame` on the cloned handle
/// while the worker keeps writing on the original.
#[cfg(unix)]
fn reader_loop(mut stream: IpcStream, tx: Sender<ConnEvent>) {
    loop {
        match read_frame(&mut stream) {
            Ok((opcode, payload)) => {
                if !dispatch_frame(opcode, payload, &tx) {
                    return;
                }
            }
            Err(err) => {
                let _ = tx.send(ConnEvent::Closed(err.to_string()));
                return;
            }
        }
    }
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::io::AsRawHandle;

    #[link(name = "kernel32")]
    extern "system" {
        fn PeekNamedPipe(
            hnamedpipe: *mut c_void,
            lpbuffer: *mut c_void,
            nbuffer_size: u32,
            lpbytes_read: *mut u32,
            lptotal_bytes_avail: *mut u32,
            lpbytes_left_this_message: *mut u32,
        ) -> i32;
    }

    /// Bytes waiting to be read on the pipe, without consuming them and
    /// without blocking. Fails once Discord has closed the other end.
    pub fn bytes_available(file: &std::fs::File) -> io::Result<u32> {
        let mut available = 0u32;
        let ok = unsafe {
            PeekNamedPipe(
                file.as_raw_handle() as *mut c_void,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(available)
        }
    }
}

/// A synchronous Windows named-pipe handle serializes I/O: a `ReadFile`
/// parked in the reader thread would stall every `SET_ACTIVITY` write from
/// the worker until Discord happened to send something. Instead, poll with
/// `PeekNamedPipe` and only read bytes that are already buffered, so no
/// read ever blocks while the writer needs the handle.
#[cfg(windows)]
fn reader_loop(mut stream: IpcStream, tx: Sender<ConnEvent>) {
    let mut pending: Vec<u8> = Vec::new();
    loop {
        let available = match win32::bytes_available(&stream) {
            Ok(n) => n as usize,
            Err(err) => {
                let _ = tx.send(ConnEvent::Closed(err.to_string()));
                return;
            }
        };
        if available == 0 {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let mut chunk = vec![0u8; available.min(64 * 1024)];
        match stream.read(&mut chunk) {
            Ok(0) => {
                let _ = tx.send(ConnEvent::Closed(format!(
                    "Discord closed the pipe ({})",
                    io::ErrorKind::UnexpectedEof
                )));
                return;
            }
            Ok(n) => pending.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => {
                let _ = tx.send(ConnEvent::Closed(err.to_string()));
                return;
            }
        }
        // Dispatch every complete frame now buffered.
        loop {
            if pending.len() < 8 {
                break;
            }
            let opcode = u32::from_le_bytes([pending[0], pending[1], pending[2], pending[3]]);
            let length =
                u32::from_le_bytes([pending[4], pending[5], pending[6], pending[7]]) as usize;
            if length > MAX_FRAME_BYTES {
                let _ = tx.send(ConnEvent::Closed(
                    "Discord IPC frame exceeds the size limit".into(),
                ));
                return;
            }
            if pending.len() < 8 + length {
                break;
            }
            let payload = pending[8..8 + length].to_vec();
            pending.drain(..8 + length);
            if !dispatch_frame(opcode, payload, &tx) {
                return;
            }
        }
    }
}

/// Log Discord's replies: READY is harmless, ERROR carries a useful message
/// (for example a rejected application ID) worth surfacing in the log.
fn log_frame(value: &Value) {
    let evt = value.get("evt").and_then(Value::as_str).unwrap_or("");
    match evt {
        "READY" => {
            let user = value
                .pointer("/data/user/username")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            tracing::debug!("Discord Rich Presence ready (Discord user: {user})");
        }
        "ERROR" => {
            let message = value
                .pointer("/data/message")
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            tracing::warn!("Discord Rich Presence error: {message}");
        }
        _ => tracing::trace!("Discord IPC frame: {value}"),
    }
}

// ─── Activity JSON ─────────────────────────────────────────────────────────

fn activity_json(activity: &Activity) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert(
        "details".into(),
        json!(truncate_utf8(&activity.details, MAX_TEXT_BYTES)),
    );
    if let Some(state) = &activity.state {
        obj.insert("state".into(), json!(truncate_utf8(state, MAX_TEXT_BYTES)));
    }
    obj.insert(
        "assets".into(),
        json!({
            "large_image": LARGE_IMAGE_URL,
            "large_text": LARGE_IMAGE_TEXT,
        }),
    );
    obj.insert(
        "timestamps".into(),
        json!({ "start": launcher_started_at_ms() }),
    );
    obj.insert(
        "buttons".into(),
        json!([{ "label": DISCORD_BUTTON_LABEL, "url": DISCORD_BUTTON_URL }]),
    );
    Value::Object(obj)
}

/// Elapsed-time anchor: the first moment the presence is built (launcher
/// startup), kept stable across every activity update so Discord's timer runs
/// continuously instead of restarting on every tab switch.
fn launcher_started_at_ms() -> u64 {
    static START_MS: OnceLock<u64> = OnceLock::new();
    *START_MS.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    })
}

/// Clip to at most `max_bytes` without splitting a UTF-8 code point.
fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

// ─── Framing ───────────────────────────────────────────────────────────────

fn write_frame(stream: &mut impl Write, opcode: u32, payload: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(8 + payload.len());
    frame.extend_from_slice(&opcode.to_le_bytes());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(payload);
    stream.write_all(&frame)?;
    stream.flush()
}

/// Read one complete frame (only the Unix reader and the unit tests use this;
/// the Windows reader parses frames out of its non-blocking byte buffer).
#[cfg_attr(windows, allow(dead_code))]
fn read_frame(stream: &mut impl Read) -> io::Result<(u32, Vec<u8>)> {
    let mut header = [0u8; 8];
    stream.read_exact(&mut header)?;
    let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if length > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Discord IPC frame exceeds the size limit",
        ));
    }
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload)?;
    Ok((opcode, payload))
}

// ─── Platform endpoints ────────────────────────────────────────────────────

#[cfg(windows)]
fn connect_ipc() -> io::Result<IpcStream> {
    use std::fs::OpenOptions;
    let mut last_err = io::Error::new(io::ErrorKind::NotFound, "no Discord IPC pipe found");
    for slot in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{slot}");
        match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(pipe) => return Ok(pipe),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

#[cfg(unix)]
fn connect_ipc() -> io::Result<IpcStream> {
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;

    // Discord's IPC sockets live in the user runtime dir (Linux) or temp
    // dir; Flatpak and Snap builds tuck theirs under sandbox subfolders.
    let mut roots: Vec<PathBuf> = Vec::new();
    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Some(dir) = std::env::var_os(var) {
            if !dir.is_empty() {
                roots.push(PathBuf::from(dir));
            }
        }
    }
    roots.push(PathBuf::from("/tmp"));

    let sandboxes = [
        "",
        "app/com.discordapp.Discord",
        "app/com.discordapp.DiscordCanary",
        "app/com.discordapp.DiscordPTB",
        "snap.discord",
        "snap.discord-canary",
        "snap.discord-ptb",
    ];

    let mut last_err = io::Error::new(io::ErrorKind::NotFound, "no Discord IPC socket found");
    let mut tried: Vec<PathBuf> = Vec::new();
    for root in &roots {
        if !root.is_dir() {
            continue;
        }
        for sandbox in sandboxes {
            let base = if sandbox.is_empty() {
                root.clone()
            } else {
                root.join(sandbox)
            };
            if !sandbox.is_empty() && !base.is_dir() {
                continue;
            }
            for slot in 0..10 {
                let path = base.join(format!("discord-ipc-{slot}"));
                if tried.contains(&path) {
                    continue;
                }
                tried.push(path.clone());
                match UnixStream::connect(&path) {
                    Ok(stream) => return Ok(stream),
                    Err(err) => last_err = err,
                }
            }
        }
    }
    Err(last_err)
}

// ─── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation_respects_utf8_boundaries() {
        assert_eq!(truncate_utf8("hello", 10), "hello");
        assert_eq!(truncate_utf8("hello", 3), "hel");
        // "é" is two bytes; a cut in the middle must back off to a boundary.
        assert_eq!(truncate_utf8("ééé", 3), "é");
    }

    #[test]
    fn activity_json_carries_expected_fields() {
        let json = activity_json(&Activity::discover("Modpacks", "Modrinth"));
        assert_eq!(json["details"], "Browsing Modpacks");
        assert_eq!(json["state"], "Discover · Modrinth");
        assert_eq!(json["assets"]["large_image"], LARGE_IMAGE_URL);
        assert_eq!(json["buttons"][0]["url"], DISCORD_BUTTON_URL);
        assert!(json["timestamps"]["start"].as_u64().is_some());
    }

    #[test]
    fn resolve_client_id_passes_through_trimmed_setting() {
        assert_eq!(
            resolve_client_id("  123456789012345678  "),
            "123456789012345678"
        );
    }

    #[test]
    fn frames_round_trip() {
        let mut buf = Vec::new();
        write_frame(&mut buf, OP_FRAME, br#"{"cmd":"SET_ACTIVITY"}"#).unwrap();
        let (opcode, payload) = read_frame(&mut std::io::Cursor::new(&buf)).unwrap();
        assert_eq!(opcode, OP_FRAME);
        assert_eq!(payload, br#"{"cmd":"SET_ACTIVITY"}"#);
    }

    #[test]
    fn oversized_frames_are_rejected() {
        // opcode 1, length 0x4000_0000 (1 GiB) — far past MAX_FRAME_BYTES.
        let header = [1u8, 0, 0, 0, 0, 0, 0, 0x40];
        let err = read_frame(&mut std::io::Cursor::new(&header[..])).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn handshake_and_activity_payload_shapes() {
        let handshake = json!({ "v": 1, "client_id": "123456789012345678" });
        assert_eq!(handshake["v"], 1);
        assert_eq!(handshake["client_id"], "123456789012345678");

        let activity = activity_json(&Activity::settings("Advanced features"));
        assert_eq!(activity["details"], "Tweaking settings");
        assert_eq!(activity["state"], "Settings · Advanced features");
        assert_eq!(activity["buttons"][0]["label"], DISCORD_BUTTON_LABEL);
    }
}
