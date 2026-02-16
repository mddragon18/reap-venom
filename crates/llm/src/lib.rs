//! reap-llm: LLM provider abstraction for reap-venom

mod provider;
mod openai;
mod http_provider;
pub mod copilot;
mod message;
mod agent;
mod tools;
mod tool_calling;
pub mod budget;
pub mod agent_runner;

pub use provider::{LLMProvider, ProviderConfig, create_provider, create_fallback_provider, free_providers, FreeProviderInfo};
pub use copilot::oauth_device_flow;
pub use openai::{OpenAIProvider, OpenAICompatibleProvider};
pub use http_provider::HttpProvider;
pub use message::{Message, Role, ChatHistory};
pub use agent::{SecurityAgent, AgentAction, AgentResult};
pub use tools::{
    RepoTools, ToolDefinition, ToolCall, ToolCallResult, ToolError, ToolResult,
    ListFilesInput, ListFilesOutput, ReadSliceInput, ReadSliceOutput,
    GrepInput, GrepOutput, GrepMatch, repo_tool_definitions,
};
pub use tool_calling::{
    ToolResponse, ToolMessage, OpenAITool, OpenAIToolCall,
    SchemaEnforcementConfig, SchemaParseError, parse_with_retry, parse_json_tool_calls,
    extract_and_parse,
    TriageOutput, TriagedIssue, DuplicateGroup, VerifierPlan, VerificationStep, PoCOutput,
    PlannerOutput, VerifierVerdict,
};
pub use budget::{BudgetManager, BudgetConfig, BudgetExhausted};
pub use agent_runner::{AgentSpec, AgentRunner, AgentOutput, AgentError};
