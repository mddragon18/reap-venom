use async_trait::async_trait;
use futures::StreamExt;
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};

use crate::{
    copilot::CopilotAuth,
    message::{ChatHistory, Message, Role},
    provider::{LLMProvider, ProviderConfig, TextStream},
    tool_calling::{OpenAITool, OpenAIToolCall, ToolResponse},
    tools::{ToolCall, ToolDefinition},
};

/// Truncate a string to at most `max_chars` characters, safe for multi-byte UTF-8.
fn truncate_str(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

/// Authentication strategy for API requests.
pub enum AuthStrategy {
    /// Static API key (used by Groq, OpenAI, etc.)
    Static(SecretString),
    /// GitHub Copilot: dynamic token exchange (OAuth -> session token) + extra headers
    Copilot(CopilotAuth),
}

impl AuthStrategy {
    /// Resolve the bearer token for the current request.
    /// For static keys this is instant; for Copilot it may trigger a token exchange.
    async fn resolve_bearer_token(&self) -> anyhow::Result<SecretString> {
        match self {
            Self::Static(key) => Ok(key.clone()),
            Self::Copilot(auth) => auth.session_token().await,
        }
    }

    /// Extra headers required by this auth strategy (empty for static keys).
    fn extra_headers(&self) -> Vec<(&'static str, String)> {
        match self {
            Self::Static(_) => Vec::new(),
            Self::Copilot(_) => crate::copilot::copilot_headers(),
        }
    }
}

/// Simple HTTP-based OpenAI-compatible provider
/// More flexible than async-openai, works with all providers
pub struct HttpProvider {
    client: Client,
    auth: AuthStrategy,
    api_base: String,
    config: ProviderConfig,
    provider_name: String,
    supports_tools: bool,
}

#[derive(Debug, Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ChatMessage>,
    max_tokens: u32,
    temperature: f32,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<OpenAITool>>,
}

#[derive(Debug, Serialize)]
struct ChatRequestWithTools {
    model: String,
    messages: Vec<serde_json::Value>,
    max_tokens: u32,
    temperature: f32,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<OpenAITool>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ChatMessage {
    role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<OpenAIToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

impl ChatMessage {
    fn simple(role: &str, content: &str) -> Self {
        Self {
            role: role.to_string(),
            content: Some(content.to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: Option<ResponseMessage>,
    delta: Option<Delta>,
}

#[derive(Debug, Deserialize)]
struct ResponseMessage {
    content: Option<String>,
    tool_calls: Option<Vec<OpenAIToolCall>>,
}

#[derive(Debug, Deserialize)]
struct Delta {
    content: Option<String>,
}

impl HttpProvider {
    pub fn new(
        api_key: SecretString,
        api_base: String,
        config: ProviderConfig,
        provider_name: &str,
    ) -> Self {
        // Determine if this provider supports native tool calling
        let supports_tools = matches!(
            provider_name.to_lowercase().as_str(),
            "openai" | "groq" | "together" | "openrouter" | "copilot"
        );

        Self {
            client: Client::new(),
            auth: AuthStrategy::Static(api_key),
            api_base,
            config,
            provider_name: provider_name.to_string(),
            supports_tools,
        }
    }

    /// Create a provider backed by GitHub Copilot.
    ///
    /// Uses OAuth token exchange for auth and adds required Copilot headers.
    /// Default model: `gpt-4o` (non-premium in Copilot).
    pub fn copilot(copilot_auth: CopilotAuth, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "gpt-4o".to_string()),
            max_tokens: 4096,
            ..Default::default()
        };
        Self {
            client: Client::new(),
            auth: AuthStrategy::Copilot(copilot_auth),
            api_base: crate::copilot::COPILOT_API_BASE.to_string(),
            config,
            provider_name: "copilot".to_string(),
            supports_tools: true,
        }
    }

    /// Create provider for Groq (FREE - https://console.groq.com)
    /// Note: Groq free tier has a 12,000 TPM (tokens per minute) limit.
    /// We use max_tokens=2048 to leave room for input tokens within that budget.
    pub fn groq(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "llama-3.3-70b-versatile".to_string()),
            max_tokens: 2048, // Conservative for 12k TPM free tier
            ..Default::default()
        };
        Self::new(
            api_key,
            "https://api.groq.com/openai/v1".to_string(),
            config,
            "groq",
        )
    }

    /// Create provider for OpenAI
    pub fn openai(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "gpt-4o".to_string()),
            ..Default::default()
        };
        Self::new(
            api_key,
            "https://api.openai.com/v1".to_string(),
            config,
            "openai",
        )
    }

    /// Create provider for Together.ai
    pub fn together(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "meta-llama/Llama-3.3-70B-Instruct-Turbo".to_string()),
            ..Default::default()
        };
        Self::new(
            api_key,
            "https://api.together.xyz/v1".to_string(),
            config,
            "together",
        )
    }

    /// Create provider for OpenRouter
    pub fn openrouter(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "meta-llama/llama-3.3-70b-instruct:free".to_string()),
            ..Default::default()
        };
        Self::new(
            api_key,
            "https://openrouter.ai/api/v1".to_string(),
            config,
            "openrouter",
        )
    }

    /// Create provider for Cerebras
    pub fn cerebras(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "llama-3.3-70b".to_string()),
            ..Default::default()
        };
        Self::new(
            api_key,
            "https://api.cerebras.ai/v1".to_string(),
            config,
            "cerebras",
        )
    }

    /// Create provider for SambaNova
    pub fn sambanova(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "Meta-Llama-3.1-405B-Instruct".to_string()),
            ..Default::default()
        };
        Self::new(
            api_key,
            "https://api.sambanova.ai/v1".to_string(),
            config,
            "sambanova",
        )
    }

    /// Create provider for Google Gemini
    pub fn gemini(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "gemini-2.0-flash".to_string()),
            ..Default::default()
        };
        Self::new(
            api_key,
            "https://generativelanguage.googleapis.com/v1beta/openai".to_string(),
            config,
            "gemini",
        )
    }

    /// Create a custom provider
    pub fn custom(api_key: SecretString, api_base: String, model: String, name: &str) -> Self {
        let config = ProviderConfig {
            model,
            ..Default::default()
        };
        Self::new(api_key, api_base, config, name)
    }

    fn convert_messages(&self, history: &ChatHistory) -> Vec<ChatMessage> {
        history
            .messages()
            .into_iter()
            .map(|msg| {
                ChatMessage::simple(
                    match msg.role {
                        Role::System => "system",
                        Role::User => "user",
                        Role::Assistant => "assistant",
                    },
                    &msg.content,
                )
            })
            .collect()
    }

    /// Convert tool definitions to OpenAI format
    fn convert_tools(&self, tools: &[ToolDefinition]) -> Vec<OpenAITool> {
        tools.iter().map(OpenAITool::from_definition).collect()
    }

    /// Build an authorized request builder for the chat completions endpoint.
    /// Resolves the bearer token (may trigger Copilot token exchange) and
    /// attaches any provider-specific headers.
    async fn authorized_post(&self) -> anyhow::Result<reqwest::RequestBuilder> {
        let token = self.auth.resolve_bearer_token().await?;
        let mut builder = self
            .client
            .post(format!("{}/chat/completions", self.api_base))
            .header("Authorization", format!("Bearer {}", token.expose_secret()))
            .header("Content-Type", "application/json");

        for (name, value) in self.auth.extra_headers() {
            builder = builder.header(name, value);
        }

        Ok(builder)
    }
}

#[async_trait]
impl LLMProvider for HttpProvider {
    fn name(&self) -> &str {
        &self.provider_name
    }

    fn model(&self) -> &str {
        &self.config.model
    }

    fn is_ready(&self) -> bool {
        true
    }

    async fn complete(&self, history: &ChatHistory) -> anyhow::Result<Message> {
        let request = ChatRequest {
            model: self.config.model.clone(),
            messages: self.convert_messages(history),
            max_tokens: self.config.max_tokens,
            temperature: self.config.temperature,
            stream: false,
            tools: None,
        };

        let response = self.authorized_post().await?.json(&request).send().await?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("API error {}: {}", status, error_text));
        }

        let response_text = response.text().await?;

        // Parse flexibly - ignore unknown fields
        let chat_response: ChatResponse = serde_json::from_str(&response_text).map_err(|e| {
            anyhow::anyhow!(
                "Failed to parse response: {} - Raw: {}",
                e,
                truncate_str(&response_text, 200)
            )
        })?;

        let content = chat_response
            .choices
            .first()
            .and_then(|c| c.message.as_ref())
            .and_then(|m| m.content.clone())
            .unwrap_or_default();

        Ok(Message::assistant(content))
    }

    async fn stream(&self, history: &ChatHistory) -> anyhow::Result<TextStream> {
        let request = ChatRequest {
            model: self.config.model.clone(),
            messages: self.convert_messages(history),
            max_tokens: self.config.max_tokens,
            temperature: self.config.temperature,
            stream: true,
            tools: None,
        };

        let response = self.authorized_post().await?.json(&request).send().await?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("API error {}: {}", status, error_text));
        }

        let stream = response.bytes_stream();

        let text_stream = stream.map(|result| {
            result.map_err(|e| anyhow::anyhow!("{}", e)).map(|bytes| {
                let text = String::from_utf8_lossy(&bytes);
                let mut content = String::new();

                for line in text.lines() {
                    if let Some(data) = line.strip_prefix("data: ") {
                        if data == "[DONE]" {
                            continue;
                        }
                        if let Ok(response) = serde_json::from_str::<ChatResponse>(data)
                            && let Some(c) = response.choices.first()
                            && let Some(delta) = &c.delta
                            && let Some(text) = &delta.content
                        {
                            content.push_str(text);
                        }
                    }
                }

                content
            })
        });

        Ok(Box::pin(text_stream))
    }

    fn supports_tool_calling(&self) -> bool {
        self.supports_tools
    }

    async fn complete_with_tools(
        &self,
        history: &ChatHistory,
        tools: &[ToolDefinition],
    ) -> anyhow::Result<ToolResponse> {
        // Convert tools to OpenAI format
        let openai_tools = if tools.is_empty() || !self.supports_tools {
            None
        } else {
            Some(self.convert_tools(tools))
        };

        // Convert messages
        let messages: Vec<serde_json::Value> = self
            .convert_messages(history)
            .into_iter()
            .map(|m| serde_json::to_value(m).unwrap())
            .collect();

        let request = ChatRequestWithTools {
            model: self.config.model.clone(),
            messages,
            max_tokens: self.config.max_tokens,
            temperature: self.config.temperature,
            stream: false,
            tools: openai_tools,
        };

        // Retry loop for rate limiting (429)
        let max_retries = 3;
        let mut last_error = String::new();
        for attempt in 0..=max_retries {
            let response = self.authorized_post().await?.json(&request).send().await?;

            if !response.status().is_success() {
                let status = response.status();
                let error_text = response.text().await.unwrap_or_default();

                // Handle Groq-specific tool_use_failed: the model produced a valid
                // response but Groq's API couldn't format it as a proper tool call.
                // Extract the JSON from the failed_generation field.
                if let Some(json) = Self::extract_failed_generation(&error_text) {
                    return Ok(ToolResponse::text(json));
                }

                // Handle rate limiting
                if status.as_u16() == 429 {
                    // Check if this is a daily limit (TPD) — retrying won't help
                    if Self::is_daily_limit(&error_text) {
                        let wait = Self::extract_retry_after(&error_text)
                            .map(|s| format!("~{}m", s / 60))
                            .unwrap_or_else(|| "unknown".to_string());
                        eprintln!(
                            "  [daily limit] Groq tokens-per-day (TPD) limit reached. Resets in {}. Cannot continue.",
                            wait
                        );
                        return Err(anyhow::anyhow!(
                            "Daily token limit (TPD) reached. Wait {} for reset, or switch providers. Error: {}",
                            wait,
                            truncate_str(&error_text, 300)
                        ));
                    }

                    // Per-minute rate limit — retry with backoff
                    if attempt < max_retries {
                        let wait_secs = Self::extract_retry_after(&error_text)
                            .unwrap_or(2u64.pow(attempt as u32 + 1));
                        eprintln!(
                            "  [rate limit] waiting {}s before retry ({}/{})...",
                            wait_secs,
                            attempt + 1,
                            max_retries
                        );
                        tracing::warn!(
                            attempt = attempt + 1,
                            wait_secs,
                            "Rate limited, waiting before retry"
                        );
                        tokio::time::sleep(std::time::Duration::from_secs(wait_secs)).await;
                        last_error = format!("API error {}: {}", status, error_text);
                        continue;
                    }
                }

                return Err(anyhow::anyhow!("API error {}: {}", status, error_text));
            }

            let response_text = response.text().await?;

            let chat_response: ChatResponse =
                serde_json::from_str(&response_text).map_err(|e| {
                    anyhow::anyhow!(
                        "Failed to parse response: {} - Raw: {}",
                        e,
                        truncate_str(&response_text, 200)
                    )
                })?;

            let choice = chat_response
                .choices
                .first()
                .ok_or_else(|| anyhow::anyhow!("No choices in response"))?;

            let message = choice
                .message
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("No message in choice"))?;

            // Check for tool calls
            if let Some(tool_calls) = &message.tool_calls
                && !tool_calls.is_empty()
            {
                let calls: Result<Vec<ToolCall>, _> =
                    tool_calls.iter().map(|tc| tc.to_tool_call()).collect();

                return Ok(ToolResponse::with_tools(calls?));
            }

            // No tool calls, return text response
            let content = message.content.clone().unwrap_or_default();

            // If the provider doesn't support native tool calling, try to parse JSON tool calls
            if !self.supports_tools && !tools.is_empty() {
                let parsed = crate::tool_calling::parse_json_tool_calls(&content);
                if parsed.has_tool_calls() {
                    return Ok(parsed);
                }
            }

            return Ok(ToolResponse::text(content));
        }

        // All retries exhausted
        Err(anyhow::anyhow!(
            "Rate limit exceeded after {} retries: {}",
            max_retries,
            last_error
        ))
    }
}

impl HttpProvider {
    /// Extract a retry-after delay (in seconds) from a rate limit error body.
    /// Handles patterns like:
    /// - "Please try again in 19.655s"
    /// - "Please try again in 32m24s"
    /// - "Please try again in 1h5m30s"
    fn extract_retry_after(error_body: &str) -> Option<u64> {
        if let Some(pos) = error_body.find("try again in ") {
            let after = &error_body[pos + 13..];
            let time_str: String = after
                .chars()
                .take_while(|c| {
                    c.is_ascii_digit() || *c == '.' || *c == 'h' || *c == 'm' || *c == 's'
                })
                .collect();

            // Check for Xh, Xm, Xs components
            let has_unit_letters =
                time_str.contains('h') || time_str.contains('m') || time_str.contains('s');
            if has_unit_letters {
                let mut total_secs: u64 = 0;
                let mut num_buf = String::new();
                for ch in time_str.chars() {
                    if ch.is_ascii_digit() || ch == '.' {
                        num_buf.push(ch);
                    } else {
                        if let Ok(val) = num_buf.parse::<f64>() {
                            match ch {
                                'h' => total_secs += (val * 3600.0) as u64,
                                'm' => total_secs += (val * 60.0) as u64,
                                's' => total_secs += val.ceil() as u64,
                                _ => {}
                            }
                        }
                        num_buf.clear();
                    }
                }
                if total_secs > 0 {
                    return Some(total_secs);
                }
            }

            // Fallback: plain number (seconds)
            let num_str: String = time_str
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(secs) = num_str.parse::<f64>() {
                return Some(secs.ceil() as u64);
            }
        }
        None
    }

    /// Check if a rate limit error is a daily (TPD) limit that won't reset soon.
    /// Returns true if the error mentions "tokens per day" or wait time > 5 minutes.
    fn is_daily_limit(error_body: &str) -> bool {
        let lower = error_body.to_lowercase();
        if lower.contains("tokens per day") || lower.contains("(tpd)") {
            return true;
        }
        // If the suggested wait time is > 5 minutes, treat it as a daily limit
        if let Some(wait) = Self::extract_retry_after(error_body) {
            return wait > 300;
        }
        false
    }

    /// Extract JSON from a Groq `tool_use_failed` error response.
    ///
    /// Groq returns the model's output in `failed_generation` in various formats:
    /// - `<function=respond({"key": "value"})></function>` (with parens)
    /// - `<function=triage_findings>{"key": "value"}</function>` (without parens)
    ///
    /// We extract the JSON from whichever format is present.
    fn extract_failed_generation(error_body: &str) -> Option<String> {
        #[derive(Deserialize)]
        struct ErrorResponse {
            error: ErrorDetail,
        }
        #[derive(Deserialize)]
        struct ErrorDetail {
            code: Option<String>,
            failed_generation: Option<String>,
        }

        let parsed: ErrorResponse = serde_json::from_str(error_body).ok()?;
        if parsed.error.code.as_deref() != Some("tool_use_failed") {
            return None;
        }

        let failed = parsed.error.failed_generation?;

        // Strategy 1: <function=NAME(JSON)></function> (with parens)
        if let Some(start) = failed.find('(') {
            let after = &failed[start + 1..];
            if let Some(end_tag) = after.rfind(")</function>") {
                let json_str = &after[..end_tag];
                if serde_json::from_str::<serde_json::Value>(json_str).is_ok() {
                    return Some(json_str.to_string());
                }
            }
        }

        // Strategy 2: <function=NAME>JSON</function> (no parens) or <function=NAME>{...}</function>
        if let Some(gt_pos) = failed.find('>') {
            let after = &failed[gt_pos + 1..];
            // Strip trailing </function> if present
            let content = if let Some(end) = after.rfind("</function>") {
                &after[..end]
            } else if let Some(end) = after.rfind("</function") {
                &after[..end]
            } else {
                after
            };
            let content = content.trim();
            if !content.is_empty() && serde_json::from_str::<serde_json::Value>(content).is_ok() {
                return Some(content.to_string());
            }
        }

        // Strategy 3: Just find the outermost {} anywhere in the string
        if let Some(brace_start) = failed.find('{') {
            let inner = &failed[brace_start..];
            if let Some(end) = crate::tool_calling::find_matching_brace_pub(inner, '{', '}') {
                let json_str = &inner[..end + 1];
                if serde_json::from_str::<serde_json::Value>(json_str).is_ok() {
                    return Some(json_str.to_string());
                }
            }
        }

        None
    }
}
