use thiserror::Error;

/// Result type for reap-venom operations
pub type Result<T> = std::result::Result<T, Error>;

/// Main error type for reap-venom
#[derive(Error, Debug)]
pub enum Error {
    #[error("Configuration error: {0}")]
    Config(String),

    #[error("Project not found: {0}")]
    ProjectNotFound(String),

    #[error("Parse error in {file}: {message}")]
    Parse { file: String, message: String },

    #[error("Tool error ({tool}): {message}")]
    Tool { tool: String, message: String },

    #[error("Tool not found: {0}")]
    ToolNotFound(String),

    #[error("LLM error: {0}")]
    LLM(String),

    #[error("API key not configured. Set REAP_API_KEY or OPENAI_API_KEY")]
    NoApiKey,

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("{0}")]
    Other(String),
}
