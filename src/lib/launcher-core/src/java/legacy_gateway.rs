//! The local `http://s3.amazonaws.com/MinecraftResources/` stand-in —
//! the pre-1.6 sound system's front door.
//!
//! Minecraft 1.0–1.5.2 boots its sounds through one thread
//! (`ThreadDownloadResources` — `ce` in the 1.1 jar): it GETs the bucket
//! **listing** at the root URL, walks every `<Contents><Key>` it finds,
//! downloads the files it is missing, and installs the rest with
//! `Minecraft.installResource`. That bucket is long dead — the thread
//! throws `FileNotFoundException` on the very first GET, and even a
//! fully synced `resources/` folder only helps through the thread's
//! catch fallback, which still prints the stack trace to the log on
//! every launch (the 1.1 report).
//!
//! The gateway is a tiny HTTP **forward proxy** bound on `127.0.0.1` —
//! the game's JVM is pointed at it with `-Dhttp.proxyHost/-proxyPort`,
//! so the hardcoded URL resolves to this machine instead:
//!
//! - `GET http://s3.amazonaws.com/MinecraftResources/` → an S3-shaped
//!   XML listing **generated from the synced `resources/` folder**
//!   (every file under it, `Key` = its relative path, `Size` = its
//!   length) — exactly the document the 2012 bucket served;
//! - `GET http://s3.amazonaws.com/MinecraftResources/<key>` → that file
//!   from the folder (so a partially-synced folder self-heals with no
//!   remote involved);
//! - any other request is piped through to the real origin, verbatim —
//!   the era's other HTTP (skin/cape fetches, the session join call)
//!   behaves exactly as before.
//!
//! With every listed file present at its listed size, the thread takes
//! the fast path — `installResource` for every sound — no exception, no
//! stack trace, sounds and music up. The `ce` contract details this
//! implementation mirrors: keys without a `/` are left out of the
//! listing (its `substring(0, indexOf("/"))` throws on them), and keys
//! with spaces are requested percent-encoded (decoded back here).
//!
//! The accept loop parks in 100 ms polls (a `std` listener cannot be
//! woken any other way), stops when [`LegacyGateway::stop`] is called —
//! the console drops the game's entry — or after [`IDLE_EXIT_AFTER`]
//! without a single connection, so a forgotten handle can never leave
//! a port open.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The host the 2012 bucket lived on (request matching only — the
/// gateway never talks to it).
const BUCKET_HOST: &str = "s3.amazonaws.com";

/// The path prefix of the legacy resource bucket.
const BUCKET_PREFIX: &str = "/MinecraftResources/";

/// Self-exit after this much time without any connection — the boot is
/// the only phase that talks to the bucket, so a gateway that idles this
/// long outlived its purpose.
const IDLE_EXIT_AFTER: Duration = Duration::from_secs(600);

/// How long one parked accept poll waits between stop-flag checks.
const ACCEPT_POLL: Duration = Duration::from_millis(100);

/// The running local bucket gateway. A cloneable **handle**: clones
/// share the stop flag (the accept thread owns the listener and
/// terminates on `stop` or the idle timeout).
pub struct LegacyGateway {
    /// The port the game's proxy args point at.
    pub port: u16,
    /// The synced `resources/` folder the listing and files come from.
    pub resources_dir: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Clone for LegacyGateway {
    fn clone(&self) -> Self {
        Self {
            port: self.port,
            resources_dir: self.resources_dir.clone(),
            stop: Arc::clone(&self.stop),
        }
    }
}

impl std::fmt::Debug for LegacyGateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LegacyGateway")
            .field("port", &self.port)
            .field("resources_dir", &self.resources_dir)
            .field("serving", &self.serving())
            .finish()
    }
}

impl LegacyGateway {
    /// Bind `127.0.0.1:0` and start serving `resources_dir` to the game.
    pub fn start(resources_dir: PathBuf) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        {
            let stop = Arc::clone(&stop);
            let serve_dir = resources_dir.clone();
            std::thread::Builder::new()
                .name("folamc-legacy-gateway".into())
                .spawn(move || accept_loop(listener, serve_dir, stop))?;
        }
        Ok(Self {
            port,
            resources_dir,
            stop,
        })
    }

    /// Tell the accept loop to let go of the port (idempotent; the loop
    /// also self-exits after [`IDLE_EXIT_AFTER`] without traffic).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Whether the accept loop still believes it should serve.
    pub fn serving(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }

    /// The JVM proxy arguments that route the game's HTTP through this
    /// gateway.
    pub fn proxy_args(&self) -> Vec<String> {
        vec![
            "-Dhttp.proxyHost=127.0.0.1".to_string(),
            format!("-Dhttp.proxyPort={}", self.port),
        ]
    }
}

impl Drop for LegacyGateway {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The accept loop: one poll-parked thread, one plain thread per
/// connection (the era's boot opens a handful, never a flood).
fn accept_loop(listener: TcpListener, resources_dir: PathBuf, stop: Arc<AtomicBool>) {
    let mut last_traffic = Instant::now();
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        match listener.accept() {
            Ok((stream, _addr)) => {
                last_traffic = Instant::now();
                let serve_dir = resources_dir.clone();
                // Detached: a slow client can never stall the boot's
                // other requests behind it.
                let _ = std::thread::Builder::new()
                    .name("folamc-legacy-gateway-conn".into())
                    .spawn(move || handle_connection(stream, &serve_dir));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if last_traffic.elapsed() >= IDLE_EXIT_AFTER {
                    // Nobody talked to the bucket for the whole window —
                    // the game either never booted or is long past its
                    // sound init. Let the port go.
                    return;
                }
                std::thread::sleep(ACCEPT_POLL);
            }
            Err(_) => return,
        }
    }
}

/// Serve one proxied connection. Proxy requests arrive in absolute form
/// (`GET http://host/path HTTP/1.1`) with the origin's headers; the head
/// is captured raw so a pass-through can replay it verbatim.
fn handle_connection(mut stream: TcpStream, resources_dir: &std::path::Path) {
    let Some(head) = read_request_head(&mut stream) else {
        return;
    };
    let Some(request_line) = head.request_line.clone() else {
        respond(&mut stream, "400 Bad Request", "text/plain", b"", false);
        return;
    };
    let mut parts = request_line.split(' ');
    let (method, target) = match (parts.next(), parts.next()) {
        (Some(method), Some(target)) => (method, target),
        _ => {
            respond(&mut stream, "400 Bad Request", "text/plain", b"", false);
            return;
        }
    };
    // Only GET/HEADs are known from this era; answer the rest with a
    // clean 405 rather than pretending.
    if method != "GET" && method != "HEAD" {
        respond(&mut stream, "405 Method Not Allowed", "text/plain", b"", false);
        return;
    }
    // Absolute form → host + path; anything else is not a proxy request
    // we can name an origin for.
    let Some((host, path)) = split_absolute_url(target) else {
        respond(&mut stream, "400 Bad Request", "text/plain", b"", false);
        return;
    };
    if host == BUCKET_HOST && path == BUCKET_PREFIX {
        let body = bucket_listing(resources_dir);
        respond(&mut stream, "200 OK", "application/xml", &body, method == "HEAD");
        return;
    }
    if host == BUCKET_HOST {
        if let Some(key) = path.strip_prefix(BUCKET_PREFIX) {
            serve_bucket_file(&mut stream, resources_dir, key, method == "HEAD");
            return;
        }
    }
    pass_through(&mut stream, &head);
}

/// The captured head of one request: the request line plus everything
/// through the blank line, raw, for verbatim replay.
struct RequestHead {
    /// `GET http://… HTTP/1.1` — `None` when the client never sent a
    /// complete line.
    request_line: Option<String>,
    /// The raw bytes from the start of the request through the blank line.
    raw: Vec<u8>,
}

/// Read up to the end of the HTTP head (the blank line), with a bounded
/// wait so a dead client cannot pin a thread forever.
fn read_request_head(stream: &mut TcpStream) -> Option<RequestHead> {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .ok()?;
    let mut raw = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) | Err(_) => {
                if raw.is_empty() {
                    return None;
                }
                break;
            }
            Ok(_) => {
                raw.push(byte[0]);
                if raw.ends_with(b"\r\n\r\n") || raw.ends_with(b"\n\n") {
                    break;
                }
                if raw.len() > 16 * 1024 {
                    break;
                }
            }
        }
    }
    let request_line = raw
        .split(|b| *b == b'\n')
        .next()
        .map(|line| String::from_utf8_lossy(line).trim_end_matches('\r').to_string());
    Some(RequestHead { request_line, raw })
}

/// `http://host:port/path?query` → `("host:port", "/path?query")`.
/// Paths keep their query strings verbatim (the bucket keys never have
/// one; the pass-through must not lose it).
fn split_absolute_url(target: &str) -> Option<(String, String)> {
    let rest = target.strip_prefix("http://")?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        // A bare `http://host` — the path defaults to `/`.
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return None;
    }
    Some((authority.to_string(), path.to_string()))
}

/// The S3 ListBucket document the 1.0–1.5.2 thread parses: one
/// `<Contents>` per file, `Key` = its path inside the folder, `Size` =
/// its length. Files whose key carries no `/` are skipped — the thread's
/// own `substring(0, indexOf("/"))` throws on them (they are
/// per-file-caught, but a clean listing prints nothing at all).
fn bucket_listing(resources_dir: &std::path::Path) -> Vec<u8> {
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">\n");
    xml.push_str("  <Name>MinecraftResources</Name>\n");
    let mut count = 0usize;
    walk_folder(resources_dir, "", &mut |key: &str, size: u64| {
        xml.push_str("  <Contents>\n    <Key>");
        xml_escape_into(&mut xml, key);
        xml.push_str("</Key>\n    <Size>");
        xml.push_str(&size.to_string());
        xml.push_str("</Size>\n  </Contents>\n");
        count += 1;
    });
    if count == 0 {
        tracing::warn!(
            "the legacy bucket gateway serves an empty resources folder: {}",
            resources_dir.display()
        );
    }
    xml.push_str("</ListBucketResult>\n");
    xml.into_bytes()
}

/// Every file under `dir`, as `(relative key with / separators, size)`.
fn walk_folder(dir: &std::path::Path, prefix: &str, out: &mut dyn FnMut(&str, u64)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let Some(name) = entry.file_name().into_string().ok() else {
            continue;
        };
        let key = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if file_type.is_dir() {
            walk_folder(&entry.path(), &key, out);
        } else if file_type.is_file() {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            // The thread's pass split (`substring(0, indexOf("/"))`)
            // throws on keys without a separator — never list those.
            if key.contains('/') && size > 0 {
                out(&key, size);
            }
        }
    }
}

/// Append `text` with the five XML escapes the listing can ever need.
fn xml_escape_into(xml: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => xml.push_str("&amp;"),
            '<' => xml.push_str("&lt;"),
            '>' => xml.push_str("&gt;"),
            '"' => xml.push_str("&quot;"),
            '\'' => xml.push_str("&apos;"),
            other => xml.push(other),
        }
    }
}

/// `GET /MinecraftResources/<key>` — percent-decoded, joined inside the
/// synced folder (`..` never survives), served with the game's expected
/// headers.
fn serve_bucket_file(
    stream: &mut TcpStream,
    resources_dir: &std::path::Path,
    encoded_key: &str,
    head_only: bool,
) {
    let Some(key) = percent_decode(encoded_key) else {
        respond(stream, "400 Bad Request", "text/plain", b"", false);
        return;
    };
    if key.contains("..") || key.starts_with('/') || key.starts_with('\\') {
        respond(stream, "404 Not Found", "text/plain", b"", false);
        return;
    }
    let path = resources_dir.join(&key);
    match std::fs::read(&path) {
        Ok(bytes) => respond(
            stream,
            "200 OK",
            "application/octet-stream",
            &bytes,
            head_only,
        ),
        Err(_) => respond(stream, "404 Not Found", "text/plain", b"", false),
    }
}

/// Decode `%XX` sequences (the thread URL-encodes spaces in its keys).
/// `None` only for a broken escape sequence.
fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                // A truncated escape — the URL is malformed.
                return None;
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            let decoded = u8::from_str_radix(hex, 16).ok()?;
            out.push(decoded);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// One complete response: status, length, `Connection: close` — the
/// era's HttpURLConnection takes the connection-per-answer deal without
/// complaint, and skipping keep-alive keeps the gateway trivial.
/// `head_only` answers a HEAD (headers, including the true length, but
/// no body).
fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8], head_only: bool) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    if !head_only {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

/// Anything that is not the bucket → the real origin: replay the captured
/// head verbatim, then relay bytes both ways until either side hangs up.
/// The era's other HTTP (skins, capes, the multiplayer session join)
/// behaves exactly as it would without the gateway.
fn pass_through(stream: &mut TcpStream, head: &RequestHead) {
    let Some(request_line) = head.request_line.as_deref() else {
        return;
    };
    let target = request_line.split(' ').nth(1).unwrap_or("");
    let Some((authority, _)) = split_absolute_url(target) else {
        respond(stream, "400 Bad Request", "text/plain", b"", false);
        return;
    };
    // The origin port: the request's own, else http's default.
    let host_port = match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            format!("{host}:{port}")
        }
        _ => format!("{authority}:80"),
    };
    let Ok(mut origin) = TcpStream::connect(&host_port) else {
        respond(stream, "502 Bad Gateway", "text/plain", b"", false);
        return;
    };
    let _ = origin.write_all(&head.raw);
    // Origin → client until the origin closes (the client reads its
    // answer off this pipe).
    let _ = std::io::copy(&mut origin, stream);
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder with the 1.1 sound pack's shape, three files deep.
    fn fixture_folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("folamc-gateway-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("newsound/step")).unwrap();
        std::fs::create_dir_all(dir.join("newmusic")).unwrap();
        std::fs::write(dir.join("newsound/step/grass1.ogg"), b"GRASS").unwrap();
        std::fs::write(dir.join("newmusic/hal1.ogg"), vec![7u8; 128]).unwrap();
        // A slashless key the listing must skip (ce throws on those) —
        // the real pre-1.6 index carries `pack.mcmeta` at its root.
        std::fs::write(dir.join("pack.mcmeta"), b"skip me").unwrap();
        dir
    }

    /// One raw HTTP exchange with the gateway.
    fn request(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut raw = Vec::new();
        let _ = stream.read_to_end(&mut raw);
        String::from_utf8_lossy(&raw).into_owned()
    }

    #[test]
    fn listing_carries_the_files_the_game_installs() {
        let dir = fixture_folder("listing");
        let gateway = LegacyGateway::start(dir.clone()).unwrap();
        let response = request(
            gateway.port,
            "GET http://s3.amazonaws.com/MinecraftResources/ HTTP/1.1\r\nHost: s3.amazonaws.com\r\n\r\n",
        );
        gateway.stop();

        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(response.contains("Content-Type: application/xml"), "{response}");
        // Both real keys listed, with their true sizes.
        assert!(
            response
                .contains("<Key>newsound/step/grass1.ogg</Key>\n    <Size>5</Size>"),
            "{response}"
        );
        assert!(
            response
                .contains("<Key>newmusic/hal1.ogg</Key>\n    <Size>128</Size>"),
            "{response}"
        );
        // The slashless key is skipped — ce's substring(0, indexOf("/"))
        // throws on keys without a separator.
        assert!(!response.contains("pack.mcmeta"), "{response}");
        // The document the 2012 bucket served had this shape.
        assert!(response.contains("<ListBucketResult"), "{response}");
        assert!(response.contains("MinecraftResources</Name>"), "{response}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bucket_files_serve_verbatim_and_missing_404() {
        let dir = fixture_folder("files");
        let gateway = LegacyGateway::start(dir.clone()).unwrap();
        let ok = request(
            gateway.port,
            "GET http://s3.amazonaws.com/MinecraftResources/newsound/step/grass1.ogg HTTP/1.1\r\nHost: s3.amazonaws.com\r\n\r\n",
        );
        let music = request(
            gateway.port,
            "GET http://s3.amazonaws.com/MinecraftResources/newmusic/hal1.ogg HTTP/1.1\r\nHost: s3.amazonaws.com\r\n\r\n",
        );
        let missing = request(
            gateway.port,
            "GET http://s3.amazonaws.com/MinecraftResources/newsound/absent.ogg HTTP/1.1\r\nHost: s3.amazonaws.com\r\n\r\n",
        );
        let escape = request(
            gateway.port,
            "GET http://s3.amazonaws.com/MinecraftResources/../secrets.txt HTTP/1.1\r\nHost: s3.amazonaws.com\r\n\r\n",
        );
        gateway.stop();

        assert!(ok.contains("\r\n\r\nGRASS"), "{ok}");
        assert!(music.contains("Content-Length: 128"), "{music}");
        let (_, body) = music.split_once("\r\n\r\n").unwrap();
        assert_eq!(body.len(), 128);
        assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");
        assert!(escape.starts_with("HTTP/1.1 404"), "{escape}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn proxy_args_point_the_jvm_at_the_gateway() {
        let dir = fixture_folder("args");
        let gateway = LegacyGateway::start(dir).unwrap();
        let args = gateway.proxy_args();
        gateway.stop();
        assert_eq!(
            args,
            vec![
                "-Dhttp.proxyHost=127.0.0.1".to_string(),
                format!("-Dhttp.proxyPort={}", gateway.port),
            ]
        );
    }

    #[test]
    fn stop_is_idempotent_and_serving_flips() {
        let dir = fixture_folder("stop");
        let gateway = LegacyGateway::start(dir).unwrap();
        assert!(gateway.serving());
        gateway.stop();
        assert!(!gateway.serving());
        gateway.stop();
        assert!(!gateway.serving());
    }

    #[test]
    fn absolute_urls_split_and_bare_targets_reject() {
        assert_eq!(
            split_absolute_url("http://s3.amazonaws.com/MinecraftResources/"),
            Some(("s3.amazonaws.com".into(), "/MinecraftResources/".into()))
        );
        assert_eq!(
            split_absolute_url("http://example.com"),
            Some(("example.com".into(), "/".into()))
        );
        assert_eq!(
            split_absolute_url("http://example.com/a/b?q=1"),
            Some(("example.com".into(), "/a/b?q=1".into()))
        );
        // Not absolute (a direct-form request we did not proxy) and not
        // http at all — both unusable as proxy targets.
        assert_eq!(split_absolute_url("/MinecraftResources/"), None);
        assert_eq!(split_absolute_url("https://example.com/"), None);
    }

    #[test]
    fn percent_decode_round_trips_spaces_and_hex() {
        assert_eq!(
            percent_decode("newsound/rain%20above.ogg").as_deref(),
            Some("newsound/rain above.ogg")
        );
        assert_eq!(
            percent_decode("newsound/step/grass1.ogg").as_deref(),
            Some("newsound/step/grass1.ogg")
        );
        assert_eq!(percent_decode("a%2").as_deref(), None);
    }
}
