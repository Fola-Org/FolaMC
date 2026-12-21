//! Ely.By authentication — the classic Yggdrasil username+password protocol
//! that Ely.By (an authlib-injector-compatible account service) keeps alive
//! for players without a Microsoft-owned Minecraft licence.
//!
//! Endpoints (https://authserver.ely.by):
//! - `POST /authserver/authenticate` — `{agent, username, password,
//!   clientToken, requestUser}` → `{accessToken, clientToken,
//!   selectedProfile{id, name}}`
//! - `POST /authserver/refresh` — `{accessToken, clientToken, requestUser}`
//!   → the same shape with a fresh access token.
//!
//! Two-factor codes use Ely.By's documented `password:OTP` convention — the
//! one-time code is appended to the password after a colon. Passwords are
//! never persisted: only the access token and client token are stored in
//! `Users/login_session.json`, exactly like the Microsoft flow stores its
//! tokens.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// Ely.By's auth server (authlib-injector compatible).
const AUTH_SERVER: &str = "https://authserver.ely.by";

/// The authlib-injector API root handed to the game as the java-agent
/// argument, so session checks and skins resolve against Ely.By. The launch
/// pipeline passes this at game time.
#[allow(dead_code)]
pub const AUTHLIB_INJECTOR_API: &str = "https://authserver.ely.by/api/authlib-injector";

/// A signed-in Ely.By session.
#[derive(Debug, Clone)]
pub struct ElySession {
    pub access_token: String,
    pub client_token: String,
    /// The profile id (undashed), exactly like the Microsoft flow's uuid.
    pub uuid: String,
    pub name: String,
}

#[derive(Serialize)]
struct AuthAgent {
    name: &'static str,
    version: u32,
}

#[derive(Serialize)]
struct AuthenticateRequest<'a> {
    #[serde(rename = "agent")]
    agent: AuthAgent,
    username: &'a str,
    password: &'a str,
    #[serde(rename = "clientToken")]
    client_token: &'a str,
    #[serde(rename = "requestUser")]
    request_user: bool,
}

/// The refresh request body. The launch pipeline refreshes stored Ely.By
/// sessions before play (Yggdrasil tokens carry no client-visible expiry).
#[derive(Serialize)]
#[allow(dead_code)]
struct RefreshRequest<'a> {
    #[serde(rename = "accessToken")]
    access_token: &'a str,
    #[serde(rename = "clientToken")]
    client_token: &'a str,
    #[serde(rename = "requestUser")]
    request_user: bool,
}

#[derive(Deserialize)]
struct YggdrasilResponse {
    #[serde(rename = "accessToken")]
    access_token: String,
    #[serde(rename = "clientToken")]
    client_token: String,
    #[serde(rename = "selectedProfile")]
    selected_profile: Option<YggdrasilProfile>,
}

#[derive(Deserialize)]
struct YggdrasilProfile {
    id: String,
    name: String,
}

#[derive(Deserialize, Default)]
struct YggdrasilError {
    #[serde(default)]
    error: String,
    #[serde(default, rename = "errorMessage")]
    error_message: String,
}

/// A fresh opaque client token — Ely.By asks every Yggdrasil call to carry
/// one; a random value per sign-in is fine (it is handed back on response).
fn new_client_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

async fn call(path: &str, body: &impl Serialize) -> Result<YggdrasilResponse> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(22))
        .user_agent("FolaMC/0.1 (Material 3 launcher)")
        .build()
        .context("building HTTP client")?;
    let resp = client
        .post(format!("{AUTH_SERVER}{path}"))
        .json(body)
        .send()
        .await
        .context("sending the Ely.By request")?;
    let status = resp.status();
    let text = resp.text().await.context("reading the Ely.By response")?;
    if !status.is_success() {
        let detail = serde_json::from_str::<YggdrasilError>(&text)
            .map(|e| {
                if !e.error_message.is_empty() {
                    e.error_message
                } else {
                    e.error
                }
            })
            .unwrap_or_else(|_| text.chars().take(200).collect());
        bail!("Ely.By rejected the request: {detail}");
    }
    serde_json::from_str(&text).context("parsing the Ely.By response")
}

/// Sign in with an Ely.By username (or email) and password. `otp` is the
/// optional two-factor code (sent as Ely.By's `password:OTP`).
pub async fn authenticate(username: &str, password: &str, otp: &str) -> Result<ElySession> {
    let effective_password = if otp.trim().is_empty() {
        password.to_string()
    } else {
        format!("{password}:{}", otp.trim())
    };
    let client_token = new_client_token();
    let parsed = call(
        "/authserver/authenticate",
        &AuthenticateRequest {
            agent: AuthAgent {
                name: "Minecraft",
                version: 1,
            },
            username,
            password: &effective_password,
            client_token: &client_token,
            request_user: true,
        },
    )
    .await?;
    let profile = parsed
        .selected_profile
        .ok_or_else(|| anyhow::anyhow!("this Ely.By account has no Minecraft profile"))?;
    Ok(ElySession {
        access_token: parsed.access_token,
        client_token: parsed.client_token,
        uuid: profile.id,
        name: profile.name,
    })
}

/// Blocking wrapper of [`authenticate`] for background executors.
pub fn authenticate_blocking(username: &str, password: &str, otp: &str) -> Result<ElySession> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the Ely.By auth runtime")?;
    rt.block_on(authenticate(username, password, otp))
}

/// Exchange a stored session for a fresh one. Yggdrasil tokens carry no
/// client-visible expiry, so callers refresh unconditionally before play.
#[allow(dead_code)]
pub async fn refresh(access_token: &str, client_token: &str) -> Result<ElySession> {
    let parsed = call(
        "/authserver/refresh",
        &RefreshRequest {
            access_token,
            client_token,
            request_user: true,
        },
    )
    .await?;
    let profile = parsed
        .selected_profile
        .ok_or_else(|| anyhow::anyhow!("the Ely.By profile was not found on refresh"))?;
    Ok(ElySession {
        access_token: parsed.access_token,
        client_token: parsed.client_token,
        uuid: profile.id,
        name: profile.name,
    })
}

/// Blocking wrapper of [`refresh`] for background executors.
#[allow(dead_code)]
pub fn refresh_blocking(access_token: &str, client_token: &str) -> Result<ElySession> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the Ely.By auth runtime")?;
    rt.block_on(refresh(access_token, client_token))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_tokens_differ_per_sign_in() {
        assert_ne!(new_client_token(), new_client_token());
    }
}
