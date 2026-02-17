//! GitHub Copilot OAuth device flow and session token exchange.
//!
//! Flow (all explicit opt-in via `reap auth`):
//! 1. User runs `reap auth` → chooses GitHub login → OAuth device flow
//! 2. OAuth token (`ghu_...`) is stored in reap's own auth store (`~/.config/reap/auth.json`)
//! 3. At runtime, exchange the OAuth token for a short-lived Copilot session token via
//!    `GET https://api.github.com/copilot_internal/v2/token`
//! 4. Use the session token as `Authorization: Bearer <session_token>` against
//!    `https://api.githubcopilot.com/chat/completions`
//!
//! SECURITY: This module does NOT read tokens from external directories
//! (e.g. `~/.config/github-copilot/`). All credentials come through explicit
//! user opt-in via `reap auth`.

use anyhow::{Context, Result};
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Client ID used by official Copilot extensions (copilot.vim, VS Code, etc.)
const COPILOT_CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";

/// Copilot chat completions API base
pub const COPILOT_API_BASE: &str = "https://api.githubcopilot.com";

/// Editor version header value (identifies our tool)
const EDITOR_VERSION: &str = "reap-venom/0.1.0";

/// Integration ID header
const INTEGRATION_ID: &str = "vscode-chat";

// ---------------------------------------------------------------------------
// Token types
// ---------------------------------------------------------------------------

/// A cached Copilot session token with expiry.
#[derive(Debug, Clone)]
pub struct CopilotSession {
    pub token: SecretString,
    pub expires_at: u64, // unix timestamp
}

impl CopilotSession {
    pub fn is_expired(&self) -> bool {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        // Refresh 60s before actual expiry
        now + 60 >= self.expires_at
    }
}

/// Thread-safe session cache.
#[derive(Clone)]
pub struct CopilotAuth {
    oauth_token: SecretString,
    client: Client,
    session: Arc<RwLock<Option<CopilotSession>>>,
}

impl std::fmt::Debug for CopilotAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CopilotAuth")
            .field("oauth_token", &"***")
            .finish()
    }
}

impl CopilotAuth {
    /// Create from an existing OAuth token (e.g. loaded from reap's auth store).
    pub fn from_oauth_token(token: SecretString) -> Self {
        Self {
            oauth_token: token,
            client: Client::new(),
            session: Arc::new(RwLock::new(None)),
        }
    }

    /// Get a valid session token, refreshing if needed.
    pub async fn session_token(&self) -> Result<SecretString> {
        // Fast path: check if cached token is still valid
        {
            let guard = self.session.read().await;
            if let Some(ref session) = *guard
                && !session.is_expired()
            {
                return Ok(session.token.clone());
            }
        }

        // Slow path: exchange OAuth token for a new session token
        let session = self.exchange_token().await?;
        let token = session.token.clone();
        {
            let mut guard = self.session.write().await;
            *guard = Some(session);
        }
        Ok(token)
    }

    /// Exchange the OAuth token for a Copilot session token.
    async fn exchange_token(&self) -> Result<CopilotSession> {
        #[derive(Deserialize)]
        struct TokenResponse {
            token: String,
            expires_at: u64,
        }

        let resp = self
            .client
            .get("https://api.github.com/copilot_internal/v2/token")
            .header(
                "Authorization",
                format!("Token {}", self.oauth_token.expose_secret()),
            )
            .header("User-Agent", EDITOR_VERSION)
            .send()
            .await
            .context("Failed to reach GitHub API for Copilot token exchange")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!(
                "Copilot token exchange failed (HTTP {}): {}. \
                 Make sure you have an active GitHub Copilot subscription.",
                status,
                &body[..body.len().min(300)]
            ));
        }

        let token_resp: TokenResponse = resp
            .json()
            .await
            .context("Failed to parse Copilot token response")?;

        Ok(CopilotSession {
            token: SecretString::from(token_resp.token),
            expires_at: token_resp.expires_at,
        })
    }
}

// ---------------------------------------------------------------------------
// OAuth device flow (interactive)
// ---------------------------------------------------------------------------

/// Run the GitHub OAuth device flow interactively.
///
/// Prints a user code and URL, then polls until the user authorizes.
/// Returns the OAuth access token (`ghu_...`).
pub async fn oauth_device_flow() -> Result<SecretString> {
    let client = Client::new();

    // Step 1: Request device code
    #[derive(Deserialize)]
    struct DeviceCodeResponse {
        device_code: String,
        user_code: String,
        verification_uri: String,
        interval: u64,
        // expires_in: u64,
    }

    let resp = client
        .post("https://github.com/login/device/code")
        .header("Accept", "application/json")
        .form(&[("client_id", COPILOT_CLIENT_ID), ("scope", "")])
        .send()
        .await
        .context("Failed to request device code from GitHub")?;

    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow::anyhow!("Device code request failed: {}", body));
    }

    let device: DeviceCodeResponse = resp.json().await?;

    // Step 2: Show user instructions
    eprintln!();
    eprintln!("  GitHub Copilot Authorization");
    eprintln!("  ============================");
    eprintln!("  Open:  {}", device.verification_uri);
    eprintln!("  Code:  {}", device.user_code);
    eprintln!();
    eprintln!("  Waiting for authorization...");

    // Step 3: Poll for access token
    #[derive(Deserialize)]
    struct PollResponse {
        access_token: Option<String>,
        error: Option<String>,
    }

    let interval = std::time::Duration::from_secs(device.interval.max(5));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(900); // 15 min max

    loop {
        if std::time::Instant::now() > deadline {
            return Err(anyhow::anyhow!("Authorization timed out (15 minutes)"));
        }

        tokio::time::sleep(interval).await;

        let resp = client
            .post("https://github.com/login/oauth/access_token")
            .header("Accept", "application/json")
            .form(&[
                ("client_id", COPILOT_CLIENT_ID),
                ("device_code", device.device_code.as_str()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send()
            .await?;

        let poll: PollResponse = resp.json().await?;

        if let Some(token) = poll.access_token {
            eprintln!("  Authorized!");
            eprintln!();
            return Ok(SecretString::from(token));
        }

        match poll.error.as_deref() {
            Some("authorization_pending") | Some("slow_down") => {
                // Keep polling
                continue;
            }
            Some(err) => {
                return Err(anyhow::anyhow!("Authorization failed: {}", err));
            }
            None => {
                continue;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Required headers for Copilot API requests
// ---------------------------------------------------------------------------

/// Get the extra headers needed for Copilot API requests.
pub fn copilot_headers() -> Vec<(&'static str, String)> {
    vec![
        ("Editor-Version", EDITOR_VERSION.to_string()),
        (
            "Editor-Plugin-Version",
            format!("reap-venom/{}", env!("CARGO_PKG_VERSION")),
        ),
        ("Copilot-Integration-Id", INTEGRATION_ID.to_string()),
        ("x-github-api-version", "2025-10-01".to_string()),
    ]
}
