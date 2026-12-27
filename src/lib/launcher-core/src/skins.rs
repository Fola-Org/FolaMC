//! Account skins — the Mojang texture pipeline behind the Skins tab.
//!
//! Two sources, one cache:
//! - **Bearer** (`api.minecraftservices.com/minecraft/profile`) — the
//!   signed-in account's ACTIVE skin URL + variant (classic/slim). Used
//!   whenever a Microsoft session exists (refreshed first when expired).
//! - **Session server** (`sessionserver.mojang.com/session/minecraft/
//!   profile/<uuid>`) — the same texture for any player by UUID, no auth:
//!   the `textures` property is base64 JSON carrying the skin URL (and
//!   model). The fallback when no token is usable.
//!
//! The PNG itself downloads once into `<data>/caches/skins/<hash>.png`,
//! keyed by the immutable hash in Mojang's texture URL — a texture URL is
//! content-addressed, so the file is a permanent cache entry, never stale.
//!
//! The 2D head avatar compositor (base face + hat overlay from the 64x64
//! atlas, nearest-neighbor upscale) lives here too, plus the multipart
//! skin upload to `POST /minecraft/profile/skins`.
//!
//! Why no third-party avatar APIs (Crafatar/Minotar): they rate-limit, go
//! down and serve stale caches; this walks Mojang directly and renders the
//! 2D/3D views locally.

use anyhow::{anyhow, bail, Context, Result};
use std::path::PathBuf;

/// Where the signed-in account's skin is fetched from / uploaded to.
const PROFILE_API: &str = "https://api.minecraftservices.com/minecraft/profile";
/// Any player's textures (by UUID, no auth) — the base64 `textures` blob.
const SESSION_SERVER: &str = "https://sessionserver.mojang.com/session/minecraft/profile";

/// The skin model variant: classic (4px Steve arms) or slim (3px Alex
/// arms). The upload endpoint takes the same words in lowercase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinVariant {
    Classic,
    Slim,
}

impl SkinVariant {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Slim => "slim",
        }
    }

    /// From Mojang's uppercase API words (`CLASSIC` / `SLIM`).
    fn from_api(word: &str) -> Self {
        if word.eq_ignore_ascii_case("slim") {
            Self::Slim
        } else {
            Self::Classic
        }
    }
}

/// The ACTIVE skin of one account.
#[derive(Debug, Clone)]
pub struct AccountSkin {
    pub url: String,
    pub variant: SkinVariant,
    pub player: String,
}

fn http_client() -> Result<reqwest::Client> {
    // Same shape as elyby.rs: rustls, a UA, a timeout. Skin PNGs are
    // ~1-3 KB and the two profile endpoints are tiny JSON payloads.
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .user_agent("FolaMC/0.1 (Material 3 launcher)")
        .build()
        .context("building the skins HTTP client")
}

/// The signed-in account's ACTIVE skin, straight from Mojang with the
/// account's bearer token (the same `GET /minecraft/profile` the auth
/// chain already uses — the response carries `skins[]` with one ACTIVE
/// entry whose `url` is the texture and whose `variant` is the model).
pub async fn fetch_profile_skin(bearer: &str) -> Result<AccountSkin> {
    let client = http_client()?;
    let res = client
        .get(PROFILE_API)
        .bearer_auth(bearer)
        .send()
        .await
        .context("requesting the Minecraft profile")?;
    if !res.status().is_success() {
        bail!(
            "the Minecraft profile API answered HTTP {} — the account's \
             token may be expired",
            res.status()
        );
    }
    let body: serde_json::Value = res
        .json()
        .await
        .context("parsing the Minecraft profile")?;
    let player = body
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    // skins[] — Mojang marks the applied one ACTIVE; fall back to the
    // last entry if the flag is missing (older responses).
    let skin = body
        .get("skins")
        .and_then(|s| s.as_array())
        .and_then(|list| {
            list.iter()
                .rev()
                .find(|s| s.get("state").and_then(|v| v.as_str()) == Some("ACTIVE"))
                .or_else(|| list.iter().last())
        })
        .ok_or_else(|| anyhow!("this account has no skin on the profile API"))?;
    let url = skin
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("the ACTIVE skin carries no texture URL"))?
        .to_string();
    let variant = SkinVariant::from_api(
        skin.get("variant").and_then(|v| v.as_str()).unwrap_or("CLASSIC"),
    );
    Ok(AccountSkin {
        url,
        variant,
        player,
    })
}

/// Any player's skin by UUID — no auth. The session server answers with
/// `properties[0]` (name `textures`) whose base64 value decodes to
/// `{"textures":{"SKIN":{"url":…, "metadata":{"model":"slim"}}}}`.
///
/// The sentinel every "this player has no profile" path speaks is the
/// substring "no session-server profile" — the Skins screen keys on it
/// to stay quiet (an offline-mode account NEVER has one; that is not a
/// failure worth a warning).
pub async fn fetch_sessionserver_skin(uuid: &str) -> Result<AccountSkin> {
    let uuid = uuid.trim().replace('-', "");
    if uuid.is_empty() {
        bail!("no player UUID for the session-server skin lookup");
    }
    fetch_sessionserver_from(&format!("{SESSION_SERVER}/{uuid}")).await
}

/// The session-server fetch against a full URL —
/// [`fetch_sessionserver_skin`] builds the real endpoint; tests point
/// this at a local mock.
async fn fetch_sessionserver_from(url: &str) -> Result<AccountSkin> {
    let client = http_client()?;
    let res = client
        .get(url)
        .send()
        .await
        .context("requesting the session-server profile")?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        bail!("this player has no session-server profile (HTTP 404)");
    }
    if res.status() == reqwest::StatusCode::NO_CONTENT {
        // 204 No Content is Mojang's "this UUID has no profile" — the
        // standard answer for every offline-mode account (an
        // OfflinePlayer:… UUID never had one) and for deleted profiles.
        // The body is EMPTY, and `.json()` on it died as the misleading
        // "parsing the session-server profile".
        bail!("this player has no session-server profile (HTTP 204)");
    }
    if !res.status().is_success() {
        bail!("the session server answered HTTP {}", res.status());
    }
    // Read the body as bytes first: an empty 2xx body is the same
    // "no profile" answer as a 204, not a parse error.
    let bytes = res
        .bytes()
        .await
        .context("reading the session-server profile")?;
    let body: serde_json::Value = if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        bail!("this player has no session-server profile (empty answer)");
    } else {
        serde_json::from_slice(&bytes).context("parsing the session-server profile")?
    };
    let player = body
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let value = body
        .get("properties")
        .and_then(|p| p.as_array())
        .and_then(|props| {
            props
                .iter()
                .find(|p| p.get("name").and_then(|n| n.as_str()) == Some("textures"))
        })
        .and_then(|p| p.get("value"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("the session-server profile carries no textures"))?;
    let decoded = decode_base64(value).context("decoding the textures property")?;
    let textures: serde_json::Value = serde_json::from_slice(&decoded)
        .context("parsing the decoded textures JSON")?;
    let skin = textures
        .pointer("/textures/SKIN")
        .ok_or_else(|| anyhow!("this player has no skin"))?;
    let url = skin
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("the skin carries no texture URL"))?
        .to_string();
    let variant = match skin
        .pointer("/metadata/model")
        .and_then(|v| v.as_str())
    {
        Some("slim") => SkinVariant::Slim,
        _ => SkinVariant::Classic,
    };
    Ok(AccountSkin {
        url,
        variant,
        player,
    })
}

/// Where a texture URL is cached on disk. Mojang texture URLs are
/// content-addressed (`…/texture/<hash>`), so the last path segment is
/// both a unique and an immutable key — one download per skin, forever.
fn skin_cache_path(url: &str) -> Result<PathBuf> {
    let key = url
        .rsplit('/')
        .next()
        .filter(|k| {
            !k.is_empty()
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .ok_or_else(|| anyhow!("the texture URL has no usable cache key"))?;
    let dir = crate::data::data_dir()?.join("caches").join("skins");
    std::fs::create_dir_all(&dir).context("creating the skin cache folder")?;
    Ok(dir.join(format!("{key}.png")))
}

/// Download the texture once and return the cached file's path.
pub async fn download_skin(url: &str) -> Result<PathBuf> {
    let path = skin_cache_path(url)?;
    if path.is_file() {
        return Ok(path); // immutable URL → permanent cache entry
    }
    let client = http_client()?;
    let bytes = client
        .get(url)
        .send()
        .await
        .context("downloading the skin texture")?
        .error_for_status()
        .context("the texture server rejected the download")?
        .bytes()
        .await
        .context("reading the skin texture")?;
    std::fs::write(&path, &bytes)
        .with_context(|| format!("writing the cached skin to {}", path.display()))?;
    Ok(path)
}

/// The active account's skin: `(cached PNG path, variant, player name)`.
///
/// The bearer token is refreshed first when it is expired (or near
/// expiry): the refresh walk re-signs the whole Microsoft chain and the
/// fresh session is persisted, exactly like the account manager's
/// "Update profile" button — so a returning user sees their current skin
/// without ever hitting a stale-token error. If no usable Microsoft
/// session exists, the session server answers by UUID instead (the
/// account switcher's avatar path — no auth needed).
pub fn fetch_account_skin_blocking() -> Result<(PathBuf, SkinVariant, String)> {
    // A live-enough Microsoft session, refreshed first when needed — the
    // same walk as the account manager's "Update profile" button, so a
    // returning user sees their current skin without a stale-token
    // error. Done before the async work: refresh_session_blocking drives
    // its own runtime and must not run inside one.
    let mut session = crate::auth::load_session().ok();
    let needs_refresh = session
        .as_ref()
        .is_some_and(|s| s.expires_at <= chrono::Utc::now().timestamp() + 300);
    if let (Some(old), true) = (session.as_ref(), needs_refresh) {
        if !old.ms_refresh_token.is_empty() {
            if let Ok(fresh) = crate::auth::refresh_session_blocking(&old.ms_refresh_token) {
                let _ = crate::auth::save_session(&fresh);
                let _ = crate::data::save_microsoft_session(
                    &fresh.username,
                    &fresh.mc_access_token,
                    &fresh.ms_refresh_token,
                    &fresh.uuid,
                );
                session = Some(fresh);
            }
        }
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the skin fetch runtime")?;
    rt.block_on(async {
        // Bearer path when a token survived; UUID fallback otherwise (and
        // as a retry when the token is unusable).
        let uuid = session.as_ref().map(|s| s.uuid.clone());
        let skin = match session.as_ref() {
            Some(s) if !s.mc_access_token.is_empty() => {
                match fetch_profile_skin(&s.mc_access_token).await {
                    Ok(skin) => skin,
                    Err(profile_err) => {
                        // The token was rejected — the session server may
                        // still know the player by UUID (no auth needed).
                        let uuid = uuid.clone().unwrap_or_default();
                        fetch_sessionserver_skin(&uuid).await.map_err(|srv_err| {
                            anyhow!("{profile_err}; the UUID fallback failed too: {srv_err}")
                        })?
                    }
                }
            }
            _ => {
                let uuid = crate::data::active_username()
                    .and_then(|name| crate::data::uuid_of_saved_account(&name))
                    .unwrap_or_default();
                if uuid.is_empty() {
                    bail!("no signed-in account to fetch a skin for");
                }
                fetch_sessionserver_skin(&uuid).await?
            }
        };
        let path = download_skin(&skin.url).await?;
        Ok((path, skin.variant, skin.player))
    })
}

/// Mojang only takes 64x64 skins and the legacy 64x32 layout.
fn check_uploadable(png: &[u8]) -> Result<()> {
    let (width, height) = image::load_from_memory(png)
        .map(|img| (img.width(), img.height()))
        .context("the skin is not a readable image")?;
    if width != 64 || (height != 64 && height != 32) {
        bail!("Minecraft accounts only take 64x64 skins — this one is {width}x{height}");
    }
    Ok(())
}

/// Keep an uploaded skin in the skin cache and return its path.
pub fn cache_uploaded_skin(png: &[u8]) -> Result<PathBuf> {
    let hash = sha1_smol::Sha1::from(png).digest();
    let path = skin_cache_path(&format!("uploaded-{hash}"))?;
    std::fs::write(&path, png).context("caching the uploaded skin")?;
    Ok(path)
}

/// Upload a skin PNG as the account's active skin (multipart POST to
/// `…/profile/skins`: `variant` = classic/slim + `file` = the PNG). The
/// multipart body is built by hand — reqwest's `multipart` feature is
/// deliberately not pulled in for one boundary string.
pub fn upload_skin_blocking(png: &[u8], slim: bool) -> Result<()> {
    check_uploadable(png)?;
    let session = crate::auth::load_session().context("loading the active session")?;
    if session.mc_access_token.is_empty() {
        bail!("no signed-in Microsoft account — sign in to upload skins");
    }
    // Refresh on demand: an expired token would 401 the upload.
    let token = if session.expires_at > chrono::Utc::now().timestamp() + 120 {
        session.mc_access_token.clone()
    } else {
        if session.ms_refresh_token.is_empty() {
            bail!("the Microsoft token is expired and cannot be refreshed — sign in again");
        }
        let fresh = crate::auth::refresh_session_blocking(&session.ms_refresh_token)?;
        let _ = crate::auth::save_session(&fresh);
        let _ = crate::data::save_microsoft_session(
            &fresh.username,
            &fresh.mc_access_token,
            &fresh.ms_refresh_token,
            &fresh.uuid,
        );
        fresh.mc_access_token
    };

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the skin upload runtime")?;
    rt.block_on(async {
        // One hand-built multipart body: `variant` (classic/slim) + the
        // PNG `file` part — reqwest's `multipart` feature is deliberately
        // not pulled in for one boundary string.
        fn part(
            body: &mut Vec<u8>,
            boundary: &str,
            disposition: &str,
            content_type: Option<&str>,
        ) {
            body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
            body.extend_from_slice(
                format!("Content-Disposition: form-data; {disposition}\r\n").as_bytes(),
            );
            if let Some(ct) = content_type {
                body.extend_from_slice(format!("Content-Type: {ct}\r\n").as_bytes());
            }
            body.extend_from_slice(b"\r\n");
        }

        let boundary = "folamc-skin-upload-boundary";
        let variant = if slim { "slim" } else { "classic" };
        let mut body: Vec<u8> = Vec::new();
        part(&mut body, boundary, "name=\"variant\"", None);
        body.extend_from_slice(variant.as_bytes());
        body.extend_from_slice(b"\r\n");
        part(
            &mut body,
            boundary,
            "name=\"file\"; filename=\"skin.png\"",
            Some("image/png"),
        );
        body.extend_from_slice(png);
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

        let client = http_client()?;
        let res = client
            .post(format!("{PROFILE_API}/skins"))
            .bearer_auth(&token)
            .header(
                reqwest::header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body)
            .send()
            .await
            .context("uploading the skin")?;
        if !res.status().is_success() {
            bail!("Mojang rejected the skin upload (HTTP {})", res.status());
        }
        Ok(())
    })
}

/// A cape on the account's Mojang profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileCape {
    pub id: String,
    pub alias: Option<String>,
    pub active: bool,
}

/// The active account's Microsoft bearer token, refreshed on demand.
fn active_microsoft_token_blocking() -> Result<String> {
    let session = crate::auth::load_session().context("loading the active session")?;
    if session.mc_access_token.is_empty() {
        bail!("no signed-in Microsoft account - sign in first");
    }
    if session.expires_at > chrono::Utc::now().timestamp() + 120 {
        return Ok(session.mc_access_token);
    }
    if session.ms_refresh_token.is_empty() {
        bail!("the Microsoft token is expired and cannot be refreshed - sign in again");
    }
    let fresh = crate::auth::refresh_session_blocking(&session.ms_refresh_token)?;
    let _ = crate::auth::save_session(&fresh);
    let _ = crate::data::save_microsoft_session(
        &fresh.username,
        &fresh.mc_access_token,
        &fresh.ms_refresh_token,
        &fresh.uuid,
    );
    Ok(fresh.mc_access_token)
}

fn block_on_skins<F, T>(future: F) -> Result<T>
where
    F: std::future::Future<Output = Result<T>>,
{
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the skin request runtime")?;
    rt.block_on(future)
}

/// Every cape on the signed-in Microsoft account's profile.
pub fn fetch_profile_capes_blocking() -> Result<Vec<ProfileCape>> {
    let token = active_microsoft_token_blocking()?;
    block_on_skins(async move {
        let client = http_client()?;
        let res = client
            .get(PROFILE_API)
            .bearer_auth(&token)
            .send()
            .await
            .context("requesting the Minecraft profile")?;
        if !res.status().is_success() {
            bail!("Mojang rejected the profile request (HTTP {})", res.status());
        }
        let profile: serde_json::Value =
            res.json().await.context("reading the Minecraft profile")?;
        let capes = profile
            .get("capes")
            .and_then(|c| c.as_array())
            .map(|capes| {
                capes
                    .iter()
                    .filter_map(|cape| {
                        let id = cape.get("id")?.as_str()?.to_string();
                        Some(ProfileCape {
                            id,
                            alias: cape
                                .get("alias")
                                .and_then(|a| a.as_str())
                                .filter(|a| !a.is_empty())
                                .map(str::to_string),
                            active: cape.get("state").and_then(|s| s.as_bool()).unwrap_or(false),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(capes)
    })
}

/// Set the account's active cape to `cape_id`, or clear it when `None`
/// (Mojang's `DELETE /minecraft/profile/capes/active`).
pub fn set_active_cape_blocking(cape_id: Option<&str>) -> Result<()> {
    let token = active_microsoft_token_blocking()?;
    let cape_id = cape_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string);
    block_on_skins(async move {
        let client = http_client()?;
        let url = format!("{PROFILE_API}/capes/active");
        let res = match &cape_id {
            Some(id) => client
                .put(&url)
                .bearer_auth(&token)
                .json(&serde_json::json!({ "capeId": id }))
                .send()
                .await
                .context("setting the active cape")?,
            None => client
                .delete(&url)
                .bearer_auth(&token)
                .send()
                .await
                .context("clearing the active cape")?,
        };
        if !res.status().is_success() {
            let status = res.status();
            let detail = res.text().await.unwrap_or_default();
            let detail = detail.trim();
            if detail.is_empty() {
                bail!("Mojang rejected the cape change (HTTP {status})");
            }
            bail!("Mojang rejected the cape change (HTTP {status}): {detail}");
        }
        Ok(())
    })
}

// ─── The 2D head avatar (account chip / switcher) ──────────────────────────

/// Composite the sharp 2D head avatar from a skin PNG: the 8x8 base face
/// at (8,8) with the 8x8 hat/hair overlay from (40,8) alpha-blended on
/// top, then nearest-neighbor upscaled `scale`x (8x8 -> 8*scale² pixels).
/// Legacy 64x32 skins have no hat layer — the base face stands alone.
/// HD multiples of the 64x64 atlas work through the same skin-pixel math.
pub fn head_avatar(png: &[u8], scale: u32) -> Option<image::RgbaImage> {
    let img = image::load_from_memory(png).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    if w < 64 || w % 64 != 0 {
        return None;
    }
    let s = w / 64;
    let legacy = h == 32 * s; // 64x32: no overlay layer at all
    let side = 8 * scale;
    let origin = 8 * s; // both the base face and the hat sit in rows/cols 8..16
    let hat_x = 40 * s;
    let mut out = image::RgbaImage::new(side, side);
    for oy in 0..side {
        for ox in 0..side {
            // Nearest-neighbor: never blend the atlas pixels themselves —
            // an 8x8 face scaled with any smoothing turns to mush.
            let fx = (origin + (ox / scale).min(7)).min(w - 1);
            let fy = (origin + (oy / scale).min(7)).min(h - 1);
            let mut px = img.get_pixel(fx, fy).0;
            if !legacy {
                let hx = (hat_x + (ox / scale).min(7)).min(w - 1);
                let hy = (origin + (oy / scale).min(7)).min(h - 1);
                let hat = img.get_pixel(hx, hy).0;
                if hat[3] != 0 {
                    px = alpha_over(hat, px);
                }
            }
            out.put_pixel(ox, oy, image::Rgba(px));
        }
    }
    Some(out)
}

/// Src-over alpha blend of two RGBA texels.
fn alpha_over(top: [u8; 4], bottom: [u8; 4]) -> [u8; 4] {
    // u32 math throughout: the intermediates run past u16 range
    // (255*255 + 255*255*255/255 > 65535).
    let ta = top[3] as u32;
    let ba = bottom[3] as u32;
    let out_a = ta + ba * (255 - ta) / 255;
    if out_a == 0 {
        return [0, 0, 0, 0];
    }
    let mix = |t: u32, b: u32| -> u8 {
        ((t * ta + b * ba * (255 - ta) / 255) / out_a) as u8
    };
    [
        mix(top[0] as u32, bottom[0] as u32),
        mix(top[1] as u32, bottom[1] as u32),
        mix(top[2] as u32, bottom[2] as u32),
        out_a as u8,
    ]
}

// ─── base64 (the session server's textures property) ─────────────────────

/// Standard-alphabet base64 decode (with padding), hand-rolled so the
/// crate adds no dependency for one property field.
fn decode_base64(input: &str) -> Result<Vec<u8>> {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let value_of = |c: u8| -> Option<u8> {
        ALPHABET.iter().position(|&a| a == c).map(|p| p as u8)
    };
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for &c in input.as_bytes() {
        if c == b'=' || c == b'\n' || c == b'\r' {
            continue;
        }
        let v = value_of(c).ok_or_else(|| anyhow!("bad base64 byte {:?}", c as char))?;
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_no_profile_answer_surfaces_as_no_profile_not_a_parse_error() {
        // Mojang's session server answers 204 No Content for a UUID with
        // no profile — every offline-mode account is one — with an EMPTY
        // body. The old code called `.json()` on it and the Skins tab
        // logged the scary "parsing the session-server profile"; the
        // answer must surface as the expected "no session-server
        // profile" the screen stays quiet about.
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind the mock server");
        let addr = listener.local_addr().expect("the mock server's address");
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept the client");
            let mut request = [0u8; 2048];
            let _ = socket.read(&mut request); // the headers are enough
            socket
                .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .expect("write the 204 answer");
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the test runtime");
        let error = rt
            .block_on(fetch_sessionserver_from(&format!(
                "http://{addr}/session/minecraft/profile/00000000000000000000000000000000"
            )))
            .expect_err("the 204 answer is an error");
        assert!(
            error.to_string().contains("no session-server profile"),
            "the answer must name the no-profile case, not a parse error: {error:#}"
        );
        server.join().expect("the mock server finished");
    }

    #[test]
    fn only_skin_sizes_mojang_takes_are_uploadable() {
        let png = |width, height| {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgba8(width, height)
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            bytes.into_inner()
        };
        assert!(check_uploadable(&png(64, 64)).is_ok());
        assert!(check_uploadable(&png(64, 32)).is_ok());
        assert!(check_uploadable(&png(128, 128)).is_err());
        assert!(check_uploadable(b"not a png").is_err());
    }

    #[test]
    fn base64_roundtrip() {
        // "MG_BASE64" style payload: "hello folamc" in base64.
        assert_eq!(
            decode_base64("aGVsbG8gZm9sYW1j").unwrap(),
            b"hello folamc".to_vec()
        );
        // With padding.
        assert_eq!(decode_base64("Zm9sYQ==").unwrap(), b"fola".to_vec());
        assert!(decode_base64("!!!!").is_err());
    }

    #[test]
    fn head_avatar_composites_and_upscales() {
        // A 64x64 skin with a solid red face and a half-transparent blue
        // hat region — the avatar must be 64x64 and blend the layers.
        let mut img = image::RgbaImage::new(64, 64);
        for y in 8..16u32 {
            for x in 8..16u32 {
                img.put_pixel(x, y, image::Rgba([200, 30, 30, 255]));
            }
        }
        for y in 8..16u32 {
            for x in 40..48u32 {
                img.put_pixel(x, y, image::Rgba([20, 20, 220, 200]));
            }
        }
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .unwrap();
        let avatar = head_avatar(&png_bytes, 8).expect("avatar");
        assert_eq!(avatar.dimensions(), (64, 64));
        // The center pixel blends red and blue.
        let px = avatar.get_pixel(32, 32).0;
        assert_eq!(px[3], 255);
        assert!(px[2] > px[0], "hat must tint the face: {px:?}");
    }

    #[test]
    fn head_avatar_legacy_has_no_hat() {
        let mut img = image::RgbaImage::new(64, 32);
        for y in 8..16u32 {
            for x in 8..16u32 {
                img.put_pixel(x, y, image::Rgba([10, 220, 10, 255]));
            }
        }
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .unwrap();
        let avatar = head_avatar(&png_bytes, 4).expect("avatar");
        assert_eq!(avatar.dimensions(), (32, 32));
        assert_eq!(avatar.get_pixel(16, 16).0, [10, 220, 10, 255]);
    }
}
