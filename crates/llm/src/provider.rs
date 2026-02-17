use async_trait::async_trait;
use futures::Stream;
use secrecy::SecretString;
use std::pin::Pin;

use crate::message::{ChatHistory, Message};
use crate::tool_calling::ToolResponse;
use crate::tools::ToolDefinition;

/// Configuration for an LLM provider
#[derive(Debug, Clone)]
pub struct ProviderConfig {
    pub model: String,
    pub max_tokens: u32,
    pub temperature: f32,
    pub api_base: Option<String>,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            model: "gpt-4o".to_string(),
            max_tokens: 4096,
            temperature: 0.1,
            api_base: None,
        }
    }
}

/// Stream of text chunks from LLM response
pub type TextStream = Pin<Box<dyn Stream<Item = Result<String, anyhow::Error>> + Send>>;

/// Trait for LLM providers
#[async_trait]
pub trait LLMProvider: Send + Sync {
    /// Get provider name
    fn name(&self) -> &str;

    /// Complete a chat conversation
    async fn complete(&self, history: &ChatHistory) -> anyhow::Result<Message>;

    /// Stream a chat completion
    async fn stream(&self, history: &ChatHistory) -> anyhow::Result<TextStream>;

    /// Check if provider is configured and ready
    fn is_ready(&self) -> bool;

    /// Get the current model name
    fn model(&self) -> &str;

    /// Whether this provider supports native function/tool calling
    fn supports_tool_calling(&self) -> bool {
        false
    }

    /// Complete with tool calling support.
    ///
    /// Default implementation: calls `complete()` and parses tool calls from
    /// the text response via `parse_json_tool_calls`.  Providers that support
    /// native tool calling (OpenAI, Groq, etc.) override this with their
    /// API-level implementation.
    async fn complete_with_tools(
        &self,
        history: &ChatHistory,
        _tools: &[ToolDefinition],
    ) -> anyhow::Result<ToolResponse> {
        let response = self.complete(history).await?;
        let tool_response = crate::tool_calling::parse_json_tool_calls(&response.content);
        Ok(tool_response)
    }
}

/// Information about available free providers
pub struct FreeProviderInfo {
    pub name: &'static str,
    pub signup_url: &'static str,
    pub env_var: &'static str,
    pub default_model: &'static str,
    pub description: &'static str,
}

/// Get list of free providers with signup info
pub fn free_providers() -> Vec<FreeProviderInfo> {
    vec![
        FreeProviderInfo {
            name: "groq",
            signup_url: "https://console.groq.com",
            env_var: "GROQ_API_KEY",
            default_model: "llama-3.3-70b-versatile",
            description: "Fastest inference, 14,400 req/day free",
        },
        FreeProviderInfo {
            name: "copilot",
            signup_url: "https://github.com/features/copilot",
            env_var: "GITHUB_COPILOT_TOKEN",
            default_model: "gpt-4o",
            description: "GitHub Copilot (requires subscription), auto-detected from VS Code/Neovim",
        },
        FreeProviderInfo {
            name: "gemini",
            signup_url: "https://aistudio.google.com/apikey",
            env_var: "GEMINI_API_KEY",
            default_model: "gemini-2.0-flash",
            description: "Google AI, 60 req/min free",
        },
        FreeProviderInfo {
            name: "cerebras",
            signup_url: "https://cloud.cerebras.ai",
            env_var: "CEREBRAS_API_KEY",
            default_model: "llama-3.3-70b",
            description: "Very fast inference, free tier",
        },
        FreeProviderInfo {
            name: "sambanova",
            signup_url: "https://cloud.sambanova.ai",
            env_var: "SAMBANOVA_API_KEY",
            default_model: "Meta-Llama-3.1-405B-Instruct",
            description: "Free access to 405B model",
        },
        FreeProviderInfo {
            name: "together",
            signup_url: "https://together.ai",
            env_var: "TOGETHER_API_KEY",
            default_model: "meta-llama/Llama-3.3-70B-Instruct-Turbo",
            description: "Free credits on signup",
        },
        FreeProviderInfo {
            name: "openrouter",
            signup_url: "https://openrouter.ai",
            env_var: "OPENROUTER_API_KEY",
            default_model: "meta-llama/llama-3.3-70b-instruct:free",
            description: "Some free models, aggregator",
        },
    ]
}

/// Create a provider from core config
pub fn create_provider(config: &reap_core::Config) -> anyhow::Result<Box<dyn LLMProvider>> {
    let model = if config.llm.model.is_empty() {
        None
    } else {
        Some(config.llm.model.clone())
    };

    // Copilot uses a different auth flow — no simple API key
    if config.llm.provider.to_lowercase() == "copilot" {
        return create_copilot_provider(model);
    }

    // Try to get API key from config or environment based on provider
    let api_key = get_api_key(&config.llm.provider, config.llm.api_key.clone())?;

    // Use HttpProvider for all providers - it's more flexible with response parsing
    let provider: Box<dyn LLMProvider> = match config.llm.provider.to_lowercase().as_str() {
        "openai" => Box::new(crate::http_provider::HttpProvider::openai(api_key, model)),
        "groq" => Box::new(crate::http_provider::HttpProvider::groq(api_key, model)),
        "gemini" | "google" => Box::new(crate::http_provider::HttpProvider::gemini(api_key, model)),
        "together" => Box::new(crate::http_provider::HttpProvider::together(api_key, model)),
        "openrouter" => Box::new(crate::http_provider::HttpProvider::openrouter(
            api_key, model,
        )),
        "cerebras" => Box::new(crate::http_provider::HttpProvider::cerebras(api_key, model)),
        "sambanova" => Box::new(crate::http_provider::HttpProvider::sambanova(
            api_key, model,
        )),
        "custom" => {
            let api_base =
                config.llm.api_base.clone().ok_or_else(|| {
                    anyhow::anyhow!("Custom provider requires api_base in config")
                })?;
            let model =
                model.ok_or_else(|| anyhow::anyhow!("Custom provider requires model in config"))?;
            Box::new(crate::http_provider::HttpProvider::custom(
                api_key, api_base, model, "custom",
            ))
        }
        other => {
            // Try as custom OpenAI-compatible with the provider name
            if let Some(api_base) = &config.llm.api_base {
                let model = model.unwrap_or_else(|| "default".to_string());
                Box::new(crate::http_provider::HttpProvider::custom(
                    api_key,
                    api_base.clone(),
                    model,
                    other,
                ))
            } else {
                return Err(anyhow::anyhow!(
                    "Unknown provider: '{}'. Supported: openai, groq, gemini, together, openrouter, cerebras, sambanova, copilot, custom",
                    other
                ));
            }
        }
    };

    Ok(provider)
}

/// Create a Copilot provider from an OAuth token (from auth store or env).
fn create_copilot_provider(model: Option<String>) -> anyhow::Result<Box<dyn LLMProvider>> {
    // Try env var first
    let oauth_token = if let Ok(token) = std::env::var("GITHUB_COPILOT_TOKEN") {
        secrecy::SecretString::from(token)
    } else {
        // Load from reap's auth store
        let auth_store = reap_core::AuthStore::load();
        auth_store.copilot_token().ok_or_else(|| {
            anyhow::anyhow!(
                "No GitHub Copilot token found.\n\
             Run 'reap auth' to authenticate with GitHub,\n\
             or set GITHUB_COPILOT_TOKEN environment variable."
            )
        })?
    };

    let auth = crate::copilot::CopilotAuth::from_oauth_token(oauth_token);
    Ok(Box::new(crate::http_provider::HttpProvider::copilot(
        auth, model,
    )))
}

/// Try to create a fallback provider when the primary provider hits a daily limit.
///
/// Checks the config for `fallback = "copilot"` (or other provider), then looks
/// in reap's auth store for the required credentials.
/// Returns `None` if no fallback is configured or available.
pub fn create_fallback_provider(config: &reap_core::Config) -> Option<Box<dyn LLMProvider>> {
    let fallback = config.llm.fallback.as_deref()?;

    match fallback.to_lowercase().as_str() {
        "copilot" => {
            // Check auth store for Copilot token
            let auth_store = reap_core::AuthStore::load();
            let token = auth_store.copilot_token().or_else(|| {
                std::env::var("GITHUB_COPILOT_TOKEN")
                    .ok()
                    .map(secrecy::SecretString::from)
            });

            match token {
                Some(oauth_token) => {
                    let auth = crate::copilot::CopilotAuth::from_oauth_token(oauth_token);
                    let provider = crate::http_provider::HttpProvider::copilot(auth, None);
                    tracing::info!(
                        "Copilot fallback provider created (model: {})",
                        provider.model()
                    );
                    Some(Box::new(provider))
                }
                None => {
                    tracing::info!(
                        "Fallback configured as 'copilot' but no token found. \
                         Run 'reap auth' to authenticate with GitHub."
                    );
                    None
                }
            }
        }
        other => {
            // Try to create a provider for the fallback using env vars
            let api_key = get_api_key(other, None);
            match api_key {
                Ok(key) => {
                    let provider: Box<dyn LLMProvider> = match other {
                        "groq" => Box::new(crate::http_provider::HttpProvider::groq(key, None)),
                        "openai" => Box::new(crate::http_provider::HttpProvider::openai(key, None)),
                        "gemini" | "google" => {
                            Box::new(crate::http_provider::HttpProvider::gemini(key, None))
                        }
                        "together" => {
                            Box::new(crate::http_provider::HttpProvider::together(key, None))
                        }
                        "openrouter" => {
                            Box::new(crate::http_provider::HttpProvider::openrouter(key, None))
                        }
                        "cerebras" => {
                            Box::new(crate::http_provider::HttpProvider::cerebras(key, None))
                        }
                        "sambanova" => {
                            Box::new(crate::http_provider::HttpProvider::sambanova(key, None))
                        }
                        _ => {
                            tracing::warn!("Unknown fallback provider: {}", other);
                            return None;
                        }
                    };
                    tracing::info!(
                        "Fallback provider '{}' created (model: {})",
                        other,
                        provider.model()
                    );
                    Some(provider)
                }
                Err(_) => {
                    tracing::info!(
                        "Fallback configured as '{}' but no API key found. \
                         Run 'reap auth' or set the appropriate env var.",
                        other
                    );
                    None
                }
            }
        }
    }
}

/// Get API key from config or environment variables
fn get_api_key(provider: &str, config_key: Option<SecretString>) -> anyhow::Result<SecretString> {
    // First check if key is in config
    if let Some(key) = config_key {
        return Ok(key);
    }

    // Then check provider-specific env var
    let provider_env = match provider.to_lowercase().as_str() {
        "openai" => "OPENAI_API_KEY",
        "groq" => "GROQ_API_KEY",
        "gemini" | "google" => "GEMINI_API_KEY",
        "together" => "TOGETHER_API_KEY",
        "openrouter" => "OPENROUTER_API_KEY",
        "cerebras" => "CEREBRAS_API_KEY",
        "sambanova" => "SAMBANOVA_API_KEY",
        // Copilot is handled separately in create_provider() before calling get_api_key()
        "copilot" => "GITHUB_COPILOT_TOKEN",
        _ => "",
    };

    if !provider_env.is_empty()
        && let Ok(key) = std::env::var(provider_env)
    {
        return Ok(SecretString::from(key));
    }

    // Finally check generic env var
    if let Ok(key) = std::env::var("REAP_API_KEY") {
        return Ok(SecretString::from(key));
    }

    Err(anyhow::anyhow!(
        "No API key found. Set {} or REAP_API_KEY environment variable.\n\
         Free providers available - run 'reap init' for setup help.",
        provider_env
    ))
}
