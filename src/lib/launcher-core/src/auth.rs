//! Minecraft authentication via Microsoft OAuth 2.0 Device-Code Flow.
//!
//! Copyright (c) 2026 Fola-Org / FolaMC. All Rights Reserved.
//! Proprietary — see the repository LICENSE file.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::sleep;

const CLIENT_ID: &str = "f74a930e-d3ad-4aa5-89ce-d04a0b1f9539";
const SCOPE: &str = "XboxLive.signin offline_access";

#[derive(Debug, Deserialize)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Deserialize)]
pub struct MsTokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: u64,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct MinecraftProfile {
    pub id: String,
    pub name: String,
    pub skins: Vec<serde_json::Value>,
    pub capes: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AuthSession {
    pub mc_access_token: String,
    pub ms_refresh_token: String,
    pub username: String,
    pub uuid: String,
    pub expires_at: i64,
}

pub async fn request_device_code() -> Result<DeviceCodeResponse> {
    let client = reqwest::Client::new();
    let params = [("client_id", CLIENT_ID), ("scope", SCOPE)];

    let res = client
        .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode")
        .form(&params)
        .send()
        .await?
        .error_for_status()?
        .json::<DeviceCodeResponse>()
        .await?;

    Ok(res)
}

pub async fn poll_for_token(
    device_code: &str,
    mut interval: u64,
    expires_in: u64,
) -> Result<MsTokenResponse> {
    let client = reqwest::Client::new();
    let start = std::time::Instant::now();

    loop {
        if start.elapsed().as_secs() > expires_in {
            bail!("Authentication timed out.");
        }

        sleep(Duration::from_secs(interval)).await;

        let params = [
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", CLIENT_ID),
            ("device_code", device_code),
        ];

        let res = client
            .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
            .form(&params)
            .send()
            .await?;

        if res.status().is_success() {
            let token = res.json::<MsTokenResponse>().await?;
            return Ok(token);
        }

        let err_json: serde_json::Value = res.json().await.unwrap_or_default();
        let err = err_json["error"].as_str().unwrap_or("unknown_error");

        match err {
            "authorization_pending" => continue,
            "slow_down" => interval += 5,
            "expired_token" => bail!("Device code expired. Please try again."),
            "authorization_declined" => bail!("Authentication declined."),
            _ => bail!("Failed to authenticate: {}", err),
        }
    }
}

#[derive(Deserialize)]
struct XblResponse {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    display_claims: XblClaims,
}

#[derive(Deserialize)]
struct XblClaims {
    xui: Vec<XuiClaim>,
}

#[derive(Deserialize)]
struct XuiClaim {
    uhs: String,
}

pub async fn authenticate_xbl(ms_access_token: &str) -> Result<(String, String)> {
    let client = reqwest::Client::new();
    let body = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={}", ms_access_token)
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });

    let res = client
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .json(&body)
        .send()
        .await?;

    if !res.status().is_success() {
        let status = res.status();
        let body_text = res.text().await.unwrap_or_default();
        // A refused sign-in is a recovered problem, not a launcher fault:
        // the caller reports it to the player, and the operation-level
        // error is logged where the sign-in fails. The body is kept to its
        // first 200 characters — it names the reason (a child account, a
        // blocked account) and nothing after that is worth a log line.
        let body_head: String = body_text.trim().chars().take(200).collect();
        tracing::warn!("XBL refused the sign-in — HTTP {status}: {body_head}");
        bail!("XBL HTTP {} body: {}", status, body_text);
    }

    let res = res.json::<XblResponse>().await?;

    let uhs = res
        .display_claims
        .xui
        .first()
        .context("No UHS found")?
        .uhs
        .clone();
    Ok((res.token, uhs))
}

#[derive(Deserialize)]
struct XstsResponse {
    #[serde(rename = "Token")]
    token: String,
}

pub async fn authenticate_xsts(xbl_token: &str) -> Result<String> {
    let client = reqwest::Client::new();
    let body = serde_json::json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl_token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });

    let res = client
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .json(&body)
        .send()
        .await?;

    if res.status().is_success() {
        let data = res.json::<XstsResponse>().await?;
        return Ok(data.token);
    }

    let err_json: serde_json::Value = res.json().await.unwrap_or_default();
    let xerr = err_json["XErr"].as_u64().unwrap_or(0);

    match xerr {
        2148916233 => bail!("You do not have an Xbox account."),
        2148916238 => bail!("Your account is a child account and requires parental consent."),
        _ => bail!("XSTS Authentication failed. XErr: {}", xerr),
    }
}

#[derive(Deserialize)]
struct McTokenResponse {
    access_token: String,
}

pub async fn authenticate_minecraft(uhs: &str, xsts_token: &str) -> Result<String> {
    let client = reqwest::Client::new();
    let body = serde_json::json!({
        "identityToken": format!("XBL3.0 x={};{}", uhs, xsts_token)
    });

    let res = client
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json::<McTokenResponse>()
        .await?;

    Ok(res.access_token)
}

pub async fn get_minecraft_profile(mc_access_token: &str) -> Result<MinecraftProfile> {
    let client = reqwest::Client::new();
    let res = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(mc_access_token)
        .send()
        .await?;

    if res.status() == reqwest::StatusCode::NOT_FOUND {
        bail!("Game ownership not found. You do not own Minecraft: Java Edition.");
    }

    let profile = res.error_for_status()?.json::<MinecraftProfile>().await?;

    Ok(profile)
}

/// Returns the platform-specific data directory for the FolaMC launcher,
/// creating it if it does not exist.
pub fn data_dir() -> Result<std::path::PathBuf> {
    crate::data::data_dir()
}

/// Saves the `AuthSession` to `session.json` in the data directory.
pub fn save_session(session: &AuthSession) -> Result<()> {
    let path = data_dir()?.join("session.json");
    let json = serde_json::to_string_pretty(session)?;
    std::fs::write(path, json)?;
    Ok(())
}

/// Loads `session.json` (the active auth session with its expiry).
pub fn load_session() -> Result<AuthSession> {
    let path = data_dir()?.join("session.json");
    let raw = std::fs::read_to_string(path).with_context(|| "reading session.json")?;
    serde_json::from_str(&raw).with_context(|| "parsing session.json")
}

/// Runs the Microsoft device-code flow end to end on a worker thread:
/// requests a code, waits for the user to authorize, then walks the
/// Xbox/XSTS/Minecraft chain, saves the session and reports progress over
/// `tx` with the message protocol used by the login screen and the account
/// manager: `CODE:<user_code>:<uri>`, `STATUS:<msg>` and
/// `SIGNED_IN:<username>` on success.
pub fn spawn_device_flow(generation: u64, tx: std::sync::mpsc::Sender<(u64, String)>) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            tracing::info!("Requesting Microsoft OAuth device code");
            match request_device_code().await {
                Ok(res) => {
                    tracing::info!(
                        "Device code received: user_code={} verification_uri={} expires_in={}s interval={}s",
                        res.user_code,
                        res.verification_uri,
                        res.expires_in,
                        res.interval
                    );
                    tx.send((
                        generation,
                        format!("CODE:{}:{}", res.user_code, res.verification_uri),
                    ))
                    .ok();
                    let d_code = res.device_code;
                    match poll_for_token(&d_code, res.interval, res.expires_in).await {
                        Ok(ms_token) => {
                            tx.send((generation, "STATUS:Authenticating with Xbox...".into()))
                                .ok();
                            match authenticate_xbl(&ms_token.access_token).await {
                                Ok((xbl_token, uhs)) => match authenticate_xsts(&xbl_token).await {
                                    Ok(xsts_token) => {
                                        match authenticate_minecraft(&uhs, &xsts_token).await {
                                            Ok(mc_token) => {
                                                match get_minecraft_profile(&mc_token).await {
                                                    Ok(profile) => {
                                                        let session = AuthSession {
                                                            mc_access_token: mc_token,
                                                            ms_refresh_token: ms_token
                                                                .refresh_token
                                                                .clone()
                                                                .unwrap_or_default(),
                                                            username: profile.name.clone(),
                                                            uuid: profile.id.clone(),
                                                            expires_at: chrono::Utc::now()
                                                                .timestamp()
                                                                + ms_token.expires_in as i64,
                                                        };
                                                        if let Err(e) = save_session(&session) {
                                                            tracing::error!(
                                                                "Session save failed: {e}"
                                                            );
                                                            tx.send((
                                                                generation,
                                                                format!(
                                                                    "STATUS:Auth ok, but save failed: {e}"
                                                                ),
                                                            ))
                                                            .ok();
                                                            return;
                                                        }
                                                        let _ = crate::data::save_microsoft_session(
                                                            &profile.name,
                                                            &session.mc_access_token,
                                                            &session.ms_refresh_token,
                                                            &profile.id,
                                                        );
                                                        let _ =
                                                            crate::data::set_loginscreen_skipped(
                                                                true,
                                                            );
                                                        tracing::info!(
                                                            "Signed in as {} ({}), saved to folamc/Users/",
                                                            profile.name,
                                                            profile.id
                                                        );
                                                        tx.send((
                                                            generation,
                                                            format!(
                                                                "SIGNED_IN:{}",
                                                                profile.name
                                                            ),
                                                        ))
                                                        .ok();
                                                    }
                                                    Err(e) => {
                                                        tracing::error!(
                                                            "Profile fetch failed: {e}"
                                                        );
                                                        tx.send((
                                                            generation,
                                                            format!("STATUS:{e}"),
                                                        ))
                                                        .ok();
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                tracing::error!(
                                                    "Minecraft auth failed: {e}"
                                                );
                                                tx.send((generation, format!("STATUS:{e}")))
                                                    .ok();
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        tracing::error!("XSTS auth failed: {e}");
                                        tx.send((generation, format!("STATUS:{e}"))).ok();
                                    }
                                },
                                Err(e) => {
                                    tracing::error!("XBL auth failed: {e}");
                                    tx.send((generation, format!("STATUS:{e}"))).ok();
                                }
                            }
                        }
                        Err(e) => {
                            tracing::error!("Microsoft token polling failed: {e}");
                            tx.send((generation, format!("STATUS:Auth failed: {e}"))).ok();
                        }
                    }
                }
                Err(e) => {
                    tracing::error!("Device code request failed: {e}");
                    tx.send((
                        generation,
                        format!("STATUS:Failed to request code: {e}"),
                    ))
                    .ok();
                }
            }
        });
    });
}

/// Blocking wrapper around [`refresh_token`] for background executors.
pub fn refresh_session_blocking(refresh_token_value: &str) -> Result<AuthSession> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building auth runtime")?;
    rt.block_on(refresh_token(refresh_token_value))
}

// ---------------------------------------------------------------------------
// One-shot device flow — for hosts without an event loop (the Android UI)
// ---------------------------------------------------------------------------

/// Outcome of one [`device_flow_sign_in_blocking`] cycle, serializable for
/// the JNI/JSON bridge: the caller polls on its own timer.
#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DeviceFlowStep {
    /// The user has not finished authorizing yet — poll again later.
    Pending,
    /// The flow completed; the session and the Microsoft account are saved.
    SignedIn { username: String, uuid: String },
}

/// One token-endpoint request of the device flow (no sleep, no loop):
/// `Ok(None)` = `authorization_pending`, `Ok(Some)` = the MS token.
#[allow(dead_code)]
pub async fn poll_for_token_once(device_code: &str) -> Result<Option<MsTokenResponse>> {
    let client = reqwest::Client::new();
    let params = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ("client_id", CLIENT_ID),
        ("device_code", device_code),
    ];

    let res = client
        .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
        .form(&params)
        .send()
        .await?;

    if res.status().is_success() {
        return Ok(Some(res.json::<MsTokenResponse>().await?));
    }

    let err_json: serde_json::Value = res.json().await.unwrap_or_default();
    let err = err_json["error"].as_str().unwrap_or("unknown_error");
    match err {
        "authorization_pending" => Ok(None),
        "slow_down" => Ok(None),
        "expired_token" => bail!("Device code expired. Please try again."),
        "authorization_declined" => bail!("Authentication declined."),
        _ => bail!("Failed to authenticate: {}", err),
    }
}

/// The sign-in half of [`spawn_device_flow`] as a single blocking call:
/// polls the token endpoint once and, when the user has authorized, walks
/// the Xbox/XSTS/Minecraft chain, saves the session (session.json) and the
/// Microsoft account (folamc/Users/), and returns who signed in.
pub fn device_flow_sign_in_blocking(device_code: &str) -> Result<DeviceFlowStep> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the device-code sign-in runtime")?;
    rt.block_on(async {
        let Some(ms_token) = poll_for_token_once(device_code).await? else {
            return Ok(DeviceFlowStep::Pending);
        };
        let (xbl_token, uhs) = authenticate_xbl(&ms_token.access_token).await?;
        let xsts_token = authenticate_xsts(&xbl_token).await?;
        let mc_token = authenticate_minecraft(&uhs, &xsts_token).await?;
        let profile = get_minecraft_profile(&mc_token).await?;
        let session = AuthSession {
            mc_access_token: mc_token,
            ms_refresh_token: ms_token.refresh_token.clone().unwrap_or_default(),
            username: profile.name.clone(),
            uuid: profile.id.clone(),
            expires_at: chrono::Utc::now().timestamp() + ms_token.expires_in as i64,
        };
        save_session(&session)?;
        crate::data::save_microsoft_session(
            &profile.name,
            &session.mc_access_token,
            &session.ms_refresh_token,
            &profile.id,
        )?;
        crate::data::set_loginscreen_skipped(true)?;
        tracing::info!(
            "Signed in as {} ({}), saved to folamc/Users/",
            profile.name,
            profile.id
        );
        Ok(DeviceFlowStep::SignedIn {
            username: profile.name,
            uuid: profile.id,
        })
    })
}

#[allow(dead_code)]
pub async fn refresh_token(refresh_token: &str) -> Result<AuthSession> {
    let client = reqwest::Client::new();
    let params = [
        ("grant_type", "refresh_token"),
        ("client_id", CLIENT_ID),
        ("refresh_token", refresh_token),
        ("scope", SCOPE),
    ];

    let ms_res = client
        .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
        .form(&params)
        .send()
        .await?
        .error_for_status()?
        .json::<MsTokenResponse>()
        .await?;

    let (xbl_token, uhs) = authenticate_xbl(&ms_res.access_token).await?;
    let xsts_token = authenticate_xsts(&xbl_token).await?;
    let mc_token = authenticate_minecraft(&uhs, &xsts_token).await?;
    let profile = get_minecraft_profile(&mc_token).await?;

    let expires_at = chrono::Utc::now().timestamp() + ms_res.expires_in as i64;

    Ok(AuthSession {
        mc_access_token: mc_token,
        ms_refresh_token: ms_res
            .refresh_token
            .unwrap_or_else(|| refresh_token.to_string()),
        username: profile.name,
        uuid: profile.id,
        expires_at,
    })
}
