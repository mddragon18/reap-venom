//! Structured tool calling support for LLM providers
//!
//! This module provides:
//! - OpenAI-compatible tool/function calling
//! - JSON fallback parsing for providers that don't support native tool calling
//! - Schema enforcement and self-correction loops

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::{
    tools::{ToolCall, ToolDefinition},
    ChatHistory, LLMProvider, Message, Role,
};

// ============================================================================
// OpenAI-Compatible Tool Calling Types
// ============================================================================

/// Tool definition in OpenAI format
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenAITool {
    #[serde(rename = "type")]
    pub tool_type: String,
    pub function: OpenAIFunction,
}

impl OpenAITool {
    pub fn from_definition(def: &ToolDefinition) -> Self {
        Self {
            tool_type: "function".to_string(),
            function: OpenAIFunction {
                name: def.name.clone(),
                description: Some(def.description.clone()),
                parameters: def.parameters.clone(),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenAIFunction {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub parameters: serde_json::Value,
}

/// A tool call as returned by OpenAI-compatible APIs
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenAIToolCall {
    pub id: String,
    #[serde(rename = "type")]
    pub call_type: String,
    pub function: OpenAIFunctionCall,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenAIFunctionCall {
    pub name: String,
    pub arguments: String, // JSON string
}

impl OpenAIToolCall {
    /// Convert to our internal ToolCall representation
    pub fn to_tool_call(&self) -> Result<ToolCall, serde_json::Error> {
        let arguments: serde_json::Value = serde_json::from_str(&self.function.arguments)?;
        Ok(ToolCall {
            id: self.id.clone(),
            name: self.function.name.clone(),
            arguments,
        })
    }
}

// ============================================================================
// Extended Message Types for Tool Calling
// ============================================================================

/// Message with optional tool call support
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolMessage {
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<OpenAIToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ToolMessage {
    /// Create a tool result message
    pub fn tool_result(call_id: String, name: String, content: String) -> Self {
        Self {
            role: "tool".to_string(),
            content: Some(content),
            tool_calls: None,
            tool_call_id: Some(call_id),
            name: Some(name),
        }
    }
    
    /// Create from our Message type
    pub fn from_message(msg: &Message) -> Self {
        Self {
            role: match msg.role {
                Role::System => "system".to_string(),
                Role::User => "user".to_string(),
                Role::Assistant => "assistant".to_string(),
            },
            content: Some(msg.content.clone()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        }
    }
}

// ============================================================================
// Response with Tool Calls
// ============================================================================

/// Response from the LLM that may include tool calls
#[derive(Debug, Clone)]
pub struct ToolResponse {
    /// Text content (may be None if only tool calls)
    pub content: Option<String>,
    /// Tool calls requested by the model
    pub tool_calls: Vec<ToolCall>,
    /// Whether this response completes the interaction (no more tool calls)
    pub is_final: bool,
}

impl ToolResponse {
    pub fn text(content: String) -> Self {
        Self {
            content: Some(content),
            tool_calls: Vec::new(),
            is_final: true,
        }
    }
    
    pub fn with_tools(tool_calls: Vec<ToolCall>) -> Self {
        Self {
            content: None,
            tool_calls,
            is_final: false,
        }
    }
    
    pub fn has_tool_calls(&self) -> bool {
        !self.tool_calls.is_empty()
    }
}

// ============================================================================
// Schema Enforcement + Self-Correction
// ============================================================================

/// Configuration for schema enforcement
#[derive(Debug, Clone)]
pub struct SchemaEnforcementConfig {
    /// Maximum number of retry attempts
    pub max_retries: usize,
    /// Whether to include schema in error messages
    pub include_schema_in_error: bool,
}

impl Default for SchemaEnforcementConfig {
    fn default() -> Self {
        Self {
            max_retries: 3,
            include_schema_in_error: true,
        }
    }
}

/// Errors that can occur during schema parsing
#[derive(Debug)]
pub struct SchemaParseError {
    pub message: String,
    pub raw_response: String,
    pub attempts: usize,
}

impl std::fmt::Display for SchemaParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Schema parse failed after {} attempts: {}", self.attempts, self.message)
    }
}

impl std::error::Error for SchemaParseError {}

/// Parse a structured response from the LLM with self-correction
pub async fn parse_with_retry<T, P>(
    provider: &P,
    history: &mut ChatHistory,
    config: &SchemaEnforcementConfig,
) -> Result<T, SchemaParseError>
where
    T: DeserializeOwned + serde::Serialize,
    P: LLMProvider,
{
    let mut attempts = 0;
    let mut last_error = String::new();
    let mut last_response = String::new();
    
    while attempts < config.max_retries {
        attempts += 1;
        
        let response = provider.complete(history).await
            .map_err(|e| SchemaParseError {
                message: e.to_string(),
                raw_response: String::new(),
                attempts,
            })?;
        
        last_response = response.content.clone();
        
        // Try to extract JSON from the response
        match extract_and_parse::<T>(&response.content) {
            Ok(parsed) => {
                history.add(response);
                return Ok(parsed);
            }
            Err(e) => {
                last_error = e.clone();
                
                // Add the failed response and a correction request
                history.add(response);
                
                let correction_msg = if config.include_schema_in_error {
                    format!(
                        "Your response could not be parsed. Error: {}\n\n\
                        Please respond with valid JSON only, no markdown code blocks.\n\
                        The JSON must be a single object matching the required schema.",
                        e
                    )
                } else {
                    format!(
                        "Your response could not be parsed. Error: {}\n\
                        Please try again with valid JSON only.",
                        e
                    )
                };
                
                history.add_user(&correction_msg);
            }
        }
    }
    
    Err(SchemaParseError {
        message: last_error,
        raw_response: last_response,
        attempts,
    })
}

/// Extract JSON from a response that might have markdown code blocks or extra text
pub fn extract_and_parse<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    // Try direct parse first
    if let Ok(parsed) = serde_json::from_str(text) {
        return Ok(parsed);
    }
    
    // Try to extract from markdown code block
    let json_str = extract_json_block(text);
    
    serde_json::from_str(json_str)
        .map_err(|e| format!("JSON parse error: {} (tried to parse: {}...)", e, 
            json_str.chars().take(100).collect::<String>()))
}

/// Extract JSON from markdown code blocks or find the first JSON object/array
fn extract_json_block(text: &str) -> &str {
    // Try ```json ... ``` blocks
    if let Some(start) = text.find("```json") {
        let content_start = start + 7;
        if let Some(end) = text[content_start..].find("```") {
            return text[content_start..content_start + end].trim();
        }
    }
    
    // Try ``` ... ``` blocks
    if let Some(start) = text.find("```") {
        let content_start = start + 3;
        // Skip language identifier if present
        let content_start = text[content_start..].find('\n')
            .map(|n| content_start + n + 1)
            .unwrap_or(content_start);
        if let Some(end) = text[content_start..].find("```") {
            return text[content_start..content_start + end].trim();
        }
    }
    
    // Try to find first { or [
    if let Some(start) = text.find('{') {
        // Find matching closing brace
        if let Some(end) = find_matching_brace(&text[start..], '{', '}') {
            return &text[start..start + end + 1];
        }
    }
    
    if let Some(start) = text.find('[') {
        if let Some(end) = find_matching_brace(&text[start..], '[', ']') {
            return &text[start..start + end + 1];
        }
    }
    
    text.trim()
}

/// Find the position of a matching closing brace
fn find_matching_brace(text: &str, open: char, close: char) -> Option<usize> {
    find_matching_brace_pub(text, open, close)
}

/// Public version of find_matching_brace (used by http_provider for error recovery)
pub fn find_matching_brace_pub(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    let mut in_string = false;
    let mut escape_next = false;
    
    for (i, c) in text.chars().enumerate() {
        if escape_next {
            escape_next = false;
            continue;
        }
        
        match c {
            '\\' if in_string => escape_next = true,
            '"' => in_string = !in_string,
            c if c == open && !in_string => depth += 1,
            c if c == close && !in_string => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    
    None
}

// ============================================================================
// JSON Fallback Parser for Non-Tool-Calling Providers
// ============================================================================

/// Parse tool calls from a text response (for providers without native tool calling)
/// 
/// Expects format like:
/// ```json
/// {
///   "tool_calls": [
///     { "name": "read_slice", "arguments": { "path": "src/main.rs" } }
///   ]
/// }
/// ```
/// 
/// Or just a text response for the final answer.
pub fn parse_json_tool_calls(text: &str) -> ToolResponse {
    #[derive(Deserialize)]
    struct ToolCallsWrapper {
        tool_calls: Vec<JsonToolCall>,
    }
    
    #[derive(Deserialize)]
    struct JsonToolCall {
        name: String,
        arguments: serde_json::Value,
    }
    
    // Try to parse as tool calls
    let json_block = extract_json_block(text);
    
    if let Ok(wrapper) = serde_json::from_str::<ToolCallsWrapper>(json_block) {
        let tool_calls: Vec<ToolCall> = wrapper.tool_calls
            .into_iter()
            .enumerate()
            .map(|(i, tc)| ToolCall {
                id: format!("call_{}", i),
                name: tc.name,
                arguments: tc.arguments,
            })
            .collect();
        
        if !tool_calls.is_empty() {
            return ToolResponse::with_tools(tool_calls);
        }
    }
    
    // Not tool calls, treat as final text response
    ToolResponse::text(text.to_string())
}

// ============================================================================
// Structured Output Types for Agents
// ============================================================================

/// Schema for triage agent output
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TriageOutput {
    /// Reasoning about the findings
    pub reasoning: String,
    /// Issues identified (deduplicated/enriched findings)
    pub issues: Vec<TriagedIssue>,
    /// Findings that were marked as duplicates
    pub duplicates: Vec<DuplicateGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TriagedIssue {
    /// Unique issue ID
    pub id: String,
    /// Issue title
    pub title: String,
    /// Severity: Critical, High, Medium, Low, Informational, Gas
    pub severity: String,
    /// Confidence: High, Medium, Low
    pub confidence: String,
    /// Status: open, likely_fp, confirmed, needs_verification
    pub status: String,
    /// Related finding IDs from the input
    pub related_findings: Vec<String>,
    /// Evidence citations (file:line references)
    pub evidence: Vec<String>,
    /// Description of the issue
    pub description: String,
    /// Recommended fix
    pub recommendation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DuplicateGroup {
    /// The canonical finding ID
    pub canonical: String,
    /// Duplicate finding IDs
    pub duplicates: Vec<String>,
    /// Reason for considering them duplicates
    pub reason: String,
}

/// Schema for verifier agent output
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VerifierPlan {
    /// Issue ID being verified
    pub issue_id: String,
    /// Steps to take
    pub steps: Vec<VerificationStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VerificationStep {
    /// Tool to run
    pub tool: String,
    /// Arguments for the tool
    pub args: serde_json::Value,
    /// What this step verifies
    pub purpose: String,
}

/// Schema for PoC agent output
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PoCOutput {
    /// Issue ID this PoC is for
    pub issue_id: String,
    /// Whether a PoC was successfully generated
    pub success: bool,
    /// Path where the test should be written
    pub test_path: String,
    /// The Foundry test code
    pub test_code: String,
    /// Explanation of the PoC
    pub explanation: String,
}

/// Schema for planner agent output
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlannerOutput {
    /// Reasoning about the project and plan
    pub reasoning: String,
    /// Ordered list of stage names to execute
    pub stages: Vec<String>,
    /// How many top issues to verify (0 = skip verification)
    pub verify_top_n: usize,
    /// Which tools to run (e.g., ["slither", "aderyn"])
    pub tools_to_run: Vec<String>,
    /// Model recommendation: "sweep" or "deep"
    pub model_recommendation: String,
}

/// Schema for verifier verdict (output after running verification steps)
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VerifierVerdict {
    /// Issue ID that was verified
    pub issue_id: String,
    /// Verdict: "confirmed", "likely_fp", "needs_more_info"
    pub verdict: String,
    /// Confidence adjustment (-1.0 to +1.0)
    #[serde(default)]
    pub confidence_delta: f32,
    /// Reasoning for the verdict
    #[serde(default)]
    pub reasoning: String,
    /// Evidence gathered during verification
    #[serde(default, deserialize_with = "deserialize_evidence")]
    pub evidence: Vec<String>,
}

/// Flexibly deserialize `evidence` — handles:
/// - `["a", "b"]` (correct)
/// - `{"key": "value", ...}` (convert to `["key: value", ...]`)
/// - `"single string"` (wrap in vec)
/// - missing / null (empty vec)
fn deserialize_evidence<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value: serde_json::Value = serde::Deserialize::deserialize(deserializer)?;
    match value {
        serde_json::Value::Array(arr) => {
            Ok(arr.into_iter().map(|v| match v {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            }).collect())
        }
        serde_json::Value::Object(map) => {
            Ok(map.into_iter().map(|(k, v)| {
                match v {
                    serde_json::Value::String(s) => format!("{}: {}", k, s),
                    other => format!("{}: {}", k, other),
                }
            }).collect())
        }
        serde_json::Value::String(s) => Ok(vec![s]),
        serde_json::Value::Null => Ok(Vec::new()),
        other => Ok(vec![other.to_string()]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_extract_json_block() {
        // Direct JSON
        let text = r#"{"foo": "bar"}"#;
        assert_eq!(extract_json_block(text), text);
        
        // Markdown code block
        let text = "Here's the response:\n```json\n{\"foo\": \"bar\"}\n```\nThat's it.";
        assert_eq!(extract_json_block(text), r#"{"foo": "bar"}"#);
        
        // Plain code block
        let text = "```\n{\"foo\": \"bar\"}\n```";
        assert_eq!(extract_json_block(text), r#"{"foo": "bar"}"#);
        
        // Inline JSON with text around it
        let text = "Here is the result: {\"value\": 42} and that's all.";
        assert_eq!(extract_json_block(text), r#"{"value": 42}"#);
    }
    
    #[test]
    fn test_parse_json_tool_calls() {
        let text = r#"```json
{
    "tool_calls": [
        { "name": "list_files", "arguments": { "glob": "*.sol" } }
    ]
}
```"#;
        
        let response = parse_json_tool_calls(text);
        assert!(response.has_tool_calls());
        assert_eq!(response.tool_calls.len(), 1);
        assert_eq!(response.tool_calls[0].name, "list_files");
    }
    
    #[test]
    fn test_parse_text_response() {
        let text = "I've analyzed the code and found no issues.";
        let response = parse_json_tool_calls(text);
        assert!(!response.has_tool_calls());
        assert!(response.is_final);
        assert_eq!(response.content.unwrap(), text);
    }
    
    #[test]
    fn test_nested_json_extraction() {
        let text = r#"{"outer": {"inner": {"deep": "value"}}}"#;
        let result = extract_json_block(text);
        assert_eq!(result, text);
        
        // With extra text
        let text = "Prefix {\"a\": {\"b\": 1}} suffix";
        let result = extract_json_block(text);
        assert_eq!(result, r#"{"a": {"b": 1}}"#);
    }
}
