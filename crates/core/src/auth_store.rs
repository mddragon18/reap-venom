//! Auth store: persists credentials in reap's own config directory.
//!
//! Location: `~/.config/reap/auth.json` (or equivalent via `ProjectDirs`).
//!
//! Format:
//! ```json
//! {
//!   "copilot": { "oauth_token": "ghu_xxx", "created_at": "2025-..." },
//!   "groq":    { "api_key": "gsk_xxx" }
//! }
//! ```
//!
//! SECURITY: This file stores secrets at rest. We rely on OS file permissions
//! (0600 on Unix) to protect it.

use directories::ProjectDirs;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// A stored credential entry for a provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthEntry {
    /// OAuth token (for Copilot)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oauth_token: Option<String>,
    /// API key (for Groq, OpenAI, etc.)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// When the credential was stored
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

/// The full auth store.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AuthStore {
    #[serde(flatten)]
    pub entries: HashMap<String, AuthEntry>,
}

impl AuthStore {
    /// Path to the auth store file.
    pub fn path() -> PathBuf {
        if let Some(proj_dirs) = ProjectDirs::from("io", "reap-venom", "reap") {
            proj_dirs.config_dir().join("auth.json")
        } else {
            let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
            PathBuf::from(home)
                .join(".config")
                .join("reap")
                .join("auth.json")
        }
    }

    /// Load the auth store from disk. Returns empty store if file doesn't exist.
    pub fn load() -> Self {
        let path = Self::path();
        match std::fs::read_to_string(&path) {
            Ok(content) => serde_json::from_str(&content).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// Save the auth store to disk. Creates parent directory if needed.
    /// Sets file permissions to 0600 on Unix.
    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let content = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, &content)?;

        // Set restrictive permissions on Unix
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o600);
            std::fs::set_permissions(&path, perms)?;
        }

        Ok(())
    }

    /// Store a Copilot OAuth token.
    pub fn set_copilot_token(&mut self, oauth_token: &str) {
        self.entries.insert(
            "copilot".to_string(),
            AuthEntry {
                oauth_token: Some(oauth_token.to_string()),
                api_key: None,
                created_at: Some(chrono::Utc::now().to_rfc3339()),
            },
        );
    }

    /// Store an API key for a provider.
    pub fn set_api_key(&mut self, provider: &str, api_key: &str) {
        self.entries.insert(
            provider.to_string(),
            AuthEntry {
                oauth_token: None,
                api_key: Some(api_key.to_string()),
                created_at: Some(chrono::Utc::now().to_rfc3339()),
            },
        );
    }

    /// Get the Copilot OAuth token if stored.
    pub fn copilot_token(&self) -> Option<SecretString> {
        self.entries
            .get("copilot")
            .and_then(|e| e.oauth_token.as_ref())
            .filter(|t| !t.is_empty())
            .map(|t| SecretString::from(t.clone()))
    }

    /// Get an API key for a provider if stored.
    pub fn api_key(&self, provider: &str) -> Option<SecretString> {
        self.entries
            .get(provider)
            .and_then(|e| e.api_key.as_ref())
            .filter(|k| !k.is_empty())
            .map(|k| SecretString::from(k.clone()))
    }

    /// Check if Copilot credentials are stored.
    pub fn has_copilot(&self) -> bool {
        self.copilot_token().is_some()
    }

    /// Check if any credential is stored for a provider.
    pub fn has_provider(&self, provider: &str) -> bool {
        if provider == "copilot" {
            return self.has_copilot();
        }
        self.api_key(provider).is_some()
    }

    /// Remove credentials for a provider.
    pub fn remove(&mut self, provider: &str) {
        self.entries.remove(provider);
    }

    /// List all stored providers.
    pub fn providers(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::ExposeSecret;

    #[test]
    fn test_auth_store_roundtrip() {
        let mut store = AuthStore::default();
        store.set_copilot_token("ghu_test123");
        store.set_api_key("groq", "gsk_test456");

        let json = serde_json::to_string_pretty(&store).unwrap();
        let loaded: AuthStore = serde_json::from_str(&json).unwrap();

        assert!(loaded.has_copilot());
        assert!(loaded.has_provider("groq"));
        assert!(!loaded.has_provider("openai"));

        // Check values round-trip
        assert_eq!(
            loaded.copilot_token().unwrap().expose_secret(),
            "ghu_test123"
        );
        assert_eq!(
            loaded.api_key("groq").unwrap().expose_secret(),
            "gsk_test456"
        );
    }

    #[test]
    fn test_auth_store_empty() {
        let store = AuthStore::default();
        assert!(!store.has_copilot());
        assert!(!store.has_provider("groq"));
        assert!(store.copilot_token().is_none());
        assert!(store.api_key("groq").is_none());
    }

    #[test]
    fn test_auth_store_remove() {
        let mut store = AuthStore::default();
        store.set_api_key("groq", "gsk_test");
        assert!(store.has_provider("groq"));
        store.remove("groq");
        assert!(!store.has_provider("groq"));
    }
}
