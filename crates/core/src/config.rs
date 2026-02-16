use directories::ProjectDirs;
use figment::{
    providers::{Env, Format, Toml},
    Figment,
};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Main configuration for reap-venom
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Config {
    /// LLM provider configuration
    #[serde(default)]
    pub llm: LLMConfig,

    /// External tools configuration
    #[serde(default)]
    pub tools: ToolsConfig,

    /// Output settings
    #[serde(default)]
    pub output: OutputConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LLMConfig {
    /// LLM provider: "openai", "anthropic", "ollama"
    #[serde(default = "default_provider")]
    pub provider: String,

    /// Model name (e.g., "gpt-4o", "claude-3-opus")
    #[serde(default = "default_model")]
    pub model: String,

    /// API key (loaded from env REAP_API_KEY or OPENAI_API_KEY)
    #[serde(skip)]
    pub api_key: Option<SecretString>,

    /// API base URL for custom endpoints
    pub api_base: Option<String>,

    /// Max tokens for responses
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,

    /// Temperature for generation
    #[serde(default = "default_temperature")]
    pub temperature: f32,

    /// Fallback provider when primary hits daily limits (e.g. "copilot")
    #[serde(default)]
    pub fallback: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ToolsConfig {
    /// Path to slither binary
    pub slither_path: Option<PathBuf>,

    /// Path to aderyn binary
    pub aderyn_path: Option<PathBuf>,

    /// Path to forge binary
    pub forge_path: Option<PathBuf>,

    /// Additional tool paths
    #[serde(default)]
    pub custom_tools: Vec<CustomTool>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CustomTool {
    pub name: String,
    pub path: PathBuf,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct OutputConfig {
    /// Output format: "text", "json", "markdown"
    #[serde(default = "default_format")]
    pub format: String,

    /// Enable colored output
    #[serde(default = "default_true")]
    pub colors: bool,

    /// Verbosity level (0-3)
    #[serde(default)]
    pub verbosity: u8,
}

fn default_provider() -> String {
    "groq".to_string() // Default to free provider
}
fn default_model() -> String {
    String::new() // Let provider choose default
}
fn default_max_tokens() -> u32 {
    4096
}
fn default_temperature() -> f32 {
    0.1
}
fn default_format() -> String {
    "text".to_string()
}
fn default_true() -> bool {
    true
}

impl Default for LLMConfig {
    fn default() -> Self {
        Self {
            provider: default_provider(),
            model: default_model(),
            api_key: None,
            api_base: None,
            max_tokens: default_max_tokens(),
            temperature: default_temperature(),
            fallback: None,
        }
    }
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            format: default_format(),
            colors: true,
            verbosity: 1,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            llm: LLMConfig::default(),
            tools: ToolsConfig::default(),
            output: OutputConfig::default(),
        }
    }
}

impl Config {
    /// Load configuration from files and environment
    pub fn load() -> crate::Result<Self> {
        let config_path = Self::config_path();

        let mut config: Config = Figment::new()
            .merge(Toml::file(&config_path))
            .merge(Env::prefixed("REAP_"))
            .extract()
            .unwrap_or_default();

        // Load API key from environment - check provider-specific vars first
        let provider = config.llm.provider.to_lowercase();
        config.llm.api_key = get_api_key_for_provider(&provider);

        Ok(config)
    }

    /// Get the config file path
    pub fn config_path() -> PathBuf {
        if let Some(proj_dirs) = ProjectDirs::from("io", "reap-venom", "reap") {
            proj_dirs.config_dir().join("config.toml")
        } else {
            PathBuf::from("~/.config/reap/config.toml")
        }
    }

    /// Check if LLM is configured
    pub fn has_llm_key(&self) -> bool {
        self.llm.api_key.is_some() || has_any_api_key()
    }
}

/// Get API key for a specific provider from environment or auth store
fn get_api_key_for_provider(provider: &str) -> Option<SecretString> {
    // Provider-specific env vars
    let provider_var = match provider {
        "groq" => "GROQ_API_KEY",
        "gemini" | "google" => "GEMINI_API_KEY",
        "together" => "TOGETHER_API_KEY",
        "openrouter" => "OPENROUTER_API_KEY",
        "cerebras" => "CEREBRAS_API_KEY",
        "sambanova" => "SAMBANOVA_API_KEY",
        "openai" => "OPENAI_API_KEY",
        "anthropic" => "ANTHROPIC_API_KEY",
        "copilot" => "GITHUB_COPILOT_TOKEN",
        _ => "",
    };

    // Try provider-specific env var first
    if !provider_var.is_empty() {
        if let Ok(key) = std::env::var(provider_var) {
            return Some(SecretString::from(key));
        }
    }

    // Then try generic env var
    if let Ok(key) = std::env::var("REAP_API_KEY") {
        return Some(SecretString::from(key));
    }

    // Finally check auth store
    let auth_store = crate::auth_store::AuthStore::load();
    if provider == "copilot" {
        return auth_store.copilot_token();
    }
    auth_store.api_key(provider)
}

/// Check if any API key is set in environment or auth store
fn has_any_api_key() -> bool {
    let vars = [
        "REAP_API_KEY",
        "GROQ_API_KEY",
        "GEMINI_API_KEY",
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
        "TOGETHER_API_KEY",
        "OPENROUTER_API_KEY",
        "CEREBRAS_API_KEY",
        "SAMBANOVA_API_KEY",
        "GITHUB_COPILOT_TOKEN",
    ];
    if vars.iter().any(|v| std::env::var(v).is_ok()) {
        return true;
    }
    // Check auth store
    let auth_store = crate::auth_store::AuthStore::load();
    !auth_store.providers().is_empty()
}
