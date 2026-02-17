use async_openai::{
    Client,
    config::OpenAIConfig,
    types::{
        ChatCompletionRequestAssistantMessage, ChatCompletionRequestMessage,
        ChatCompletionRequestSystemMessage, ChatCompletionRequestUserMessage,
        CreateChatCompletionRequestArgs,
    },
};
use async_trait::async_trait;
use futures::StreamExt;
use secrecy::{ExposeSecret, SecretString};

use crate::{
    message::{ChatHistory, Message, Role},
    provider::{LLMProvider, ProviderConfig, TextStream},
};

/// OpenAI-compatible LLM provider
/// Works with OpenAI, Groq, Together, OpenRouter, Cerebras, etc.
pub struct OpenAICompatibleProvider {
    client: Client<OpenAIConfig>,
    config: ProviderConfig,
    provider_name: String,
}

impl OpenAICompatibleProvider {
    pub fn new(api_key: SecretString, config: ProviderConfig, provider_name: &str) -> Self {
        let openai_config = OpenAIConfig::new()
            .with_api_key(api_key.expose_secret())
            .with_api_base(
                config
                    .api_base
                    .clone()
                    .unwrap_or_else(|| "https://api.openai.com/v1".to_string()),
            );

        Self {
            client: Client::with_config(openai_config),
            config,
            provider_name: provider_name.to_string(),
        }
    }

    /// Create provider for OpenAI
    pub fn openai(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "gpt-4o".to_string()),
            api_base: Some("https://api.openai.com/v1".to_string()),
            ..Default::default()
        };
        Self::new(api_key, config, "openai")
    }

    /// Create provider for Groq (FREE - https://console.groq.com)
    pub fn groq(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "llama-3.3-70b-versatile".to_string()),
            api_base: Some("https://api.groq.com/openai/v1".to_string()),
            ..Default::default()
        };
        Self::new(api_key, config, "groq")
    }

    /// Create provider for Together.ai (FREE tier - https://together.ai)
    pub fn together(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "meta-llama/Llama-3.3-70B-Instruct-Turbo".to_string()),
            api_base: Some("https://api.together.xyz/v1".to_string()),
            ..Default::default()
        };
        Self::new(api_key, config, "together")
    }

    /// Create provider for OpenRouter (FREE models available - https://openrouter.ai)
    pub fn openrouter(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "meta-llama/llama-3.3-70b-instruct:free".to_string()),
            api_base: Some("https://openrouter.ai/api/v1".to_string()),
            ..Default::default()
        };
        Self::new(api_key, config, "openrouter")
    }

    /// Create provider for Cerebras (FREE - https://cloud.cerebras.ai)
    pub fn cerebras(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "llama-3.3-70b".to_string()),
            api_base: Some("https://api.cerebras.ai/v1".to_string()),
            ..Default::default()
        };
        Self::new(api_key, config, "cerebras")
    }

    /// Create provider for SambaNova (FREE - https://cloud.sambanova.ai)
    pub fn sambanova(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "Meta-Llama-3.1-405B-Instruct".to_string()),
            api_base: Some("https://api.sambanova.ai/v1".to_string()),
            ..Default::default()
        };
        Self::new(api_key, config, "sambanova")
    }

    /// Create provider for Google AI Studio / Gemini (FREE - https://aistudio.google.com)
    pub fn gemini(api_key: SecretString, model: Option<String>) -> Self {
        let config = ProviderConfig {
            model: model.unwrap_or_else(|| "gemini-2.0-flash".to_string()),
            api_base: Some("https://generativelanguage.googleapis.com/v1beta/openai".to_string()),
            ..Default::default()
        };
        Self::new(api_key, config, "gemini")
    }

    /// Create a custom provider with any OpenAI-compatible endpoint
    pub fn custom(api_key: SecretString, api_base: String, model: String, name: &str) -> Self {
        let config = ProviderConfig {
            model,
            api_base: Some(api_base),
            ..Default::default()
        };
        Self::new(api_key, config, name)
    }

    fn convert_messages(&self, history: &ChatHistory) -> Vec<ChatCompletionRequestMessage> {
        history
            .messages()
            .into_iter()
            .map(|msg| match msg.role {
                Role::System => {
                    ChatCompletionRequestMessage::System(ChatCompletionRequestSystemMessage {
                        content:
                            async_openai::types::ChatCompletionRequestSystemMessageContent::Text(
                                msg.content,
                            ),
                        name: None,
                    })
                }
                Role::User => {
                    ChatCompletionRequestMessage::User(ChatCompletionRequestUserMessage {
                        content: async_openai::types::ChatCompletionRequestUserMessageContent::Text(
                            msg.content,
                        ),
                        name: None,
                    })
                }
                Role::Assistant => {
                    ChatCompletionRequestMessage::Assistant(ChatCompletionRequestAssistantMessage {
                        content: Some(
                            async_openai::types::ChatCompletionRequestAssistantMessageContent::Text(
                                msg.content,
                            ),
                        ),
                        name: None,
                        tool_calls: None,
                        #[allow(deprecated)]
                        function_call: None,
                        refusal: None,
                        audio: None,
                    })
                }
            })
            .collect()
    }
}

#[async_trait]
impl LLMProvider for OpenAICompatibleProvider {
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
        let request = CreateChatCompletionRequestArgs::default()
            .model(&self.config.model)
            .max_completion_tokens(self.config.max_tokens)
            .temperature(self.config.temperature)
            .messages(self.convert_messages(history))
            .build()?;

        let response = self.client.chat().create(request).await?;

        let content = response
            .choices
            .first()
            .and_then(|c| c.message.content.clone())
            .unwrap_or_default();

        Ok(Message::assistant(content))
    }

    async fn stream(&self, history: &ChatHistory) -> anyhow::Result<TextStream> {
        let request = CreateChatCompletionRequestArgs::default()
            .model(&self.config.model)
            .max_completion_tokens(self.config.max_tokens)
            .temperature(self.config.temperature)
            .messages(self.convert_messages(history))
            .build()?;

        let stream = self.client.chat().create_stream(request).await?;

        let text_stream = stream.map(|result| {
            result
                .map_err(|e| anyhow::anyhow!("{}", e))
                .map(|response| {
                    response
                        .choices
                        .first()
                        .and_then(|c| c.delta.content.clone())
                        .unwrap_or_default()
                })
        });

        Ok(Box::pin(text_stream))
    }
}

// Keep the old name for backwards compatibility
pub type OpenAIProvider = OpenAICompatibleProvider;
