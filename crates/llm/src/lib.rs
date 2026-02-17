//! reap-llm: LLM provider abstraction for reap-venom

mod agent;
pub mod agent_runner;
pub mod budget;
pub mod copilot;
mod http_provider;
mod message;
mod openai;
mod provider;
mod tool_calling;
mod tools;

pub use agent::{AgentAction, AgentResult, SecurityAgent};
pub use agent_runner::{AgentError, AgentOutput, AgentRunner, AgentSpec};
pub use budget::{BudgetConfig, BudgetExhausted, BudgetManager};
pub use copilot::oauth_device_flow;
pub use http_provider::HttpProvider;
pub use message::{ChatHistory, Message, Role};
pub use openai::{OpenAICompatibleProvider, OpenAIProvider};
pub use provider::{
    FreeProviderInfo, LLMProvider, ProviderConfig, create_fallback_provider, create_provider,
    free_providers,
};
pub use tool_calling::{
    DuplicateGroup, OpenAITool, OpenAIToolCall, PlannerOutput, PoCOutput, SchemaEnforcementConfig,
    SchemaParseError, ToolMessage, ToolResponse, TriageOutput, TriagedIssue, VerificationStep,
    VerifierPlan, VerifierVerdict, extract_and_parse, parse_json_tool_calls, parse_with_retry,
};
pub use tools::{
    GrepInput, GrepMatch, GrepOutput, ListFilesInput, ListFilesOutput, ReadSliceInput,
    ReadSliceOutput, RepoTools, ToolCall, ToolCallResult, ToolDefinition, ToolError, ToolResult,
    repo_tool_definitions,
};
