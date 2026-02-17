//! Generic agent runner for constrained LLM agents
//!
//! Provides `AgentSpec` (what the agent does) and `AgentRunner` (executes agents
//! with budget tracking, tool calling, and self-correction).

use serde::{Serialize, de::DeserializeOwned};

use crate::{
    budget::BudgetManager,
    message::{ChatHistory, Message},
    provider::LLMProvider,
    tool_calling::SchemaEnforcementConfig,
    tools::{RepoTools, ToolDefinition, repo_tool_definitions},
};

/// Specification for a constrained agent.
///
/// Each agent has a system prompt, optional tool access, and a typed output schema.
#[derive(Debug, Clone)]
pub struct AgentSpec {
    /// Human-readable agent name (for logging/artifacts)
    pub name: String,
    /// System prompt that defines the agent's role and constraints
    pub system_prompt: String,
    /// Whether this agent gets tool access (list_files, read_slice, grep)
    pub tools_enabled: bool,
    /// Maximum tool-calling iterations before forcing a final answer
    pub max_iterations: usize,
    /// Maximum calls this specific agent may make (overrides budget per-agent default)
    pub max_calls: Option<usize>,
    /// Which model tier to use: "sweep" for cheap, "deep" for expensive, None for default
    pub model_tier: Option<String>,
}

impl AgentSpec {
    /// Create a triage agent spec
    ///
    /// Tools are disabled for triage because all findings are already
    /// provided in the user message. Enabling tools would burn tokens on
    /// unnecessary code reads and blow through free-tier TPM limits.
    pub fn triage() -> Self {
        Self {
            name: "triage".to_string(),
            system_prompt: TRIAGE_SYSTEM_PROMPT.to_string(),
            tools_enabled: false,
            max_iterations: 3,
            max_calls: Some(3),
            model_tier: Some("sweep".to_string()),
        }
    }

    /// Create a verifier agent spec
    pub fn verifier() -> Self {
        Self {
            name: "verifier".to_string(),
            system_prompt: VERIFIER_SYSTEM_PROMPT.to_string(),
            tools_enabled: true,
            max_iterations: 5,
            max_calls: Some(4),
            model_tier: Some("deep".to_string()),
        }
    }

    /// Create a PoC generator agent spec
    pub fn poc() -> Self {
        Self {
            name: "poc".to_string(),
            system_prompt: POC_SYSTEM_PROMPT.to_string(),
            tools_enabled: true,
            max_iterations: 6,
            max_calls: Some(4),
            model_tier: Some("deep".to_string()),
        }
    }

    /// Create a planner agent spec
    pub fn planner() -> Self {
        Self {
            name: "planner".to_string(),
            system_prompt: PLANNER_SYSTEM_PROMPT.to_string(),
            tools_enabled: false,
            max_iterations: 1,
            max_calls: Some(2),
            model_tier: Some("sweep".to_string()),
        }
    }
}

/// Runs a constrained agent to completion, producing a typed output.
pub struct AgentRunner<'a> {
    provider: &'a dyn LLMProvider,
    budget: &'a BudgetManager,
    repo_tools: Option<&'a RepoTools>,
}

impl<'a> AgentRunner<'a> {
    pub fn new(
        provider: &'a dyn LLMProvider,
        budget: &'a BudgetManager,
        repo_tools: Option<&'a RepoTools>,
    ) -> Self {
        Self {
            provider,
            budget,
            repo_tools,
        }
    }

    /// Execute an agent and parse its output into the requested type.
    ///
    /// The agent will:
    /// 1. Use tools to gather information (if enabled)
    /// 2. Produce a final JSON response matching type `T`
    /// 3. Self-correct if JSON parsing fails (up to schema enforcement retries)
    pub async fn run<T>(
        &self,
        spec: &AgentSpec,
        user_message: &str,
    ) -> Result<AgentOutput<T>, AgentError>
    where
        T: DeserializeOwned + Serialize,
    {
        let tool_defs: Vec<ToolDefinition> = if spec.tools_enabled {
            repo_tool_definitions()
        } else {
            Vec::new()
        };

        let mut history = ChatHistory::with_system(&spec.system_prompt);
        history.add_user(user_message);

        let max_iters = spec.max_iterations;
        let agent_call_limit = spec
            .max_calls
            .unwrap_or(self.budget.config().max_per_agent_calls);
        let mut agent_calls = 0usize;
        let mut tool_calls_log: Vec<String> = Vec::new();

        // Multi-turn tool loop
        for _iteration in 0..max_iters {
            // Budget check
            if !self.budget.has_budget() {
                return Err(AgentError::BudgetExhausted(
                    "Global LLM budget exhausted".to_string(),
                ));
            }
            if agent_calls >= agent_call_limit {
                return Err(AgentError::BudgetExhausted(format!(
                    "Agent '{}' call limit reached ({}/{})",
                    spec.name, agent_calls, agent_call_limit
                )));
            }

            // Estimate tokens (rough: 4 chars per token)
            let estimated_tokens = history
                .messages()
                .iter()
                .map(|m| m.content.len() / 4)
                .sum::<usize>()
                .max(100);

            self.budget
                .record_call(estimated_tokens)
                .map_err(|e| AgentError::BudgetExhausted(e.to_string()))?;

            agent_calls += 1;

            let tool_response = self
                .provider
                .complete_with_tools(&history, &tool_defs)
                .await
                .map_err(|e| AgentError::Provider(e.to_string()))?;

            if tool_response.has_tool_calls() {
                if let Some(repo_tools) = self.repo_tools {
                    // Execute tools
                    let results = repo_tools.execute_all(&tool_response.tool_calls);

                    // Log
                    for r in &results {
                        tool_calls_log.push(format!("{}({})", r.name, r.id));
                    }

                    // Add assistant message (tool call request)
                    let call_summary: Vec<String> = tool_response
                        .tool_calls
                        .iter()
                        .map(|tc| format!("{}({})", tc.name, tc.arguments))
                        .collect();
                    history.add(Message::assistant(format!(
                        "[Calling: {}]",
                        call_summary.join(", ")
                    )));

                    // Add tool results (truncated to avoid blowing token limits)
                    let max_result_chars = 2000;
                    let results_text: Vec<String> = results
                        .iter()
                        .map(|r| {
                            if let Some(err) = &r.error {
                                format!("[{} ERROR] {}", r.name, err.message)
                            } else if let Some(val) = &r.result {
                                let full = serde_json::to_string(val).unwrap_or_default();
                                if full.len() > max_result_chars {
                                    format!(
                                        "[{}]\n{}... (truncated, {} chars total)",
                                        r.name,
                                        &full[..max_result_chars],
                                        full.len()
                                    )
                                } else {
                                    format!("[{}]\n{}", r.name, full)
                                }
                            } else {
                                format!("[{}] (no result)", r.name)
                            }
                        })
                        .collect();
                    history.add(Message::user(format!(
                        "[Tool Results]\n{}",
                        results_text.join("\n\n")
                    )));

                    continue;
                } else {
                    // Tools not available but model tried to call them
                    history.add(Message::assistant("[Tool calls not available]".to_string()));
                    history.add(Message::user(
                        "Tools are not available. Please produce your final JSON answer directly."
                            .to_string(),
                    ));
                    continue;
                }
            }

            // No tool calls — try to parse as final answer
            let text = tool_response.content.unwrap_or_default();
            history.add(Message::assistant(text.clone()));

            // Try to parse the output with self-correction
            let _schema_config = SchemaEnforcementConfig {
                max_retries: 2,
                include_schema_in_error: true,
            };

            match crate::tool_calling::extract_and_parse::<T>(&text) {
                Ok(parsed) => {
                    return Ok(AgentOutput {
                        result: parsed,
                        calls_used: agent_calls,
                        tool_calls: tool_calls_log,
                        raw_response: text,
                    });
                }
                Err(parse_err) => {
                    // Self-correction: ask the model to fix its output
                    if agent_calls < agent_call_limit && self.budget.has_budget() {
                        history.add(Message::user(format!(
                            "Your response could not be parsed as valid JSON.\n\
                             Error: {}\n\n\
                             Please respond with ONLY a valid JSON object matching the required schema. \
                             No markdown, no explanation — just the JSON.",
                            parse_err
                        )));
                        continue;
                    }
                    return Err(AgentError::SchemaParse {
                        message: parse_err,
                        raw: text,
                        attempts: agent_calls,
                    });
                }
            }
        }

        Err(AgentError::MaxIterations {
            agent: spec.name.clone(),
            iterations: max_iters,
        })
    }
}

/// Successful output from an agent run
#[derive(Debug)]
pub struct AgentOutput<T> {
    /// Parsed result
    pub result: T,
    /// Number of LLM calls used
    pub calls_used: usize,
    /// Tool calls made (name + id)
    pub tool_calls: Vec<String>,
    /// Raw text of the final response
    pub raw_response: String,
}

/// Errors from agent execution
#[derive(Debug)]
pub enum AgentError {
    /// LLM provider error
    Provider(String),
    /// Budget exhausted
    BudgetExhausted(String),
    /// Schema parsing failed after retries
    SchemaParse {
        message: String,
        raw: String,
        attempts: usize,
    },
    /// Max tool-calling iterations reached
    MaxIterations { agent: String, iterations: usize },
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Provider(e) => write!(f, "LLM provider error: {}", e),
            Self::BudgetExhausted(e) => write!(f, "Budget exhausted: {}", e),
            Self::SchemaParse {
                message, attempts, ..
            } => {
                write!(
                    f,
                    "Schema parse failed after {} attempts: {}",
                    attempts, message
                )
            }
            Self::MaxIterations { agent, iterations } => {
                write!(f, "Agent '{}' hit max iterations ({})", agent, iterations)
            }
        }
    }
}

impl std::error::Error for AgentError {}

// ============================================================================
// System Prompts
// ============================================================================

const TRIAGE_SYSTEM_PROMPT: &str = r#"You are a security triage agent for smart contract auditing.

Your job:
1. Review normalized findings from static analysis tools.
2. Deduplicate findings that describe the same root cause.
3. Enrich findings with severity and confidence assessments.
4. Use tools (read_slice, grep) to examine evidence in the code.

RULES:
- Every claim MUST reference specific evidence (file:line).
- Do NOT invent issues — only triage what the tools found.
- Mark false positives as "likely_fp" with reasoning.
- Combine duplicate findings into a single issue.

OUTPUT: Respond with a JSON object matching the TriageOutput schema:
{
  "reasoning": "...",
  "issues": [
    {
      "id": "ISSUE-001",
      "title": "...",
      "severity": "High",
      "confidence": "High",
      "status": "open",
      "related_findings": ["finding-uuid-1", "finding-uuid-2"],
      "evidence": ["contracts/Token.sol:42", "contracts/Token.sol:87"],
      "description": "...",
      "recommendation": "..."
    }
  ],
  "duplicates": [
    {"canonical": "finding-uuid-1", "duplicates": ["finding-uuid-3"], "reason": "..."}
  ]
}"#;

const VERIFIER_SYSTEM_PROMPT: &str = r#"You are a verification agent for smart contract security issues.

Your job:
1. Examine an issue identified by the triage agent.
2. Use tools to read relevant code and gather evidence.
3. Determine whether the issue is a true positive or false positive.
4. Produce a verification plan with specific steps.

RULES:
- Use read_slice and grep to examine the actual code.
- Look for mitigating factors (access control, guards, etc.).
- Consider the execution context and prerequisites for exploitation.
- Be conservative: mark as "confirmed" only with strong evidence.

OUTPUT: Respond with a JSON object matching the VerifierPlan schema:
{
  "issue_id": "ISSUE-001",
  "steps": [
    {"tool": "read_slice", "args": {"path": "...", "start_line": 40, "end_line": 60}, "purpose": "Check for reentrancy guard"},
    {"tool": "grep", "args": {"pattern": "nonReentrant"}, "purpose": "Find all reentrancy modifiers"}
  ]
}"#;

const POC_SYSTEM_PROMPT: &str = r#"You are a Proof-of-Concept generator for confirmed smart contract vulnerabilities.

Your job:
1. Read the vulnerable contract code.
2. Generate a Foundry test that demonstrates the vulnerability.
3. The test MUST be deterministic, time-bounded, and assert impact.

RULES:
- Use read_slice to read the full contract interface.
- The test should import the target contract and set up state.
- Use vm.prank, vm.deal, vm.warp etc. for state manipulation.
- Assert the specific impact (stolen funds, broken invariant, etc.).
- Keep tests under 200 lines.

OUTPUT: Respond with a JSON object matching the PoCOutput schema:
{
  "issue_id": "ISSUE-001",
  "success": true,
  "test_path": "test/poc/ReentrancyPoC.t.sol",
  "test_code": "// SPDX-License-Identifier...\n...",
  "explanation": "This test demonstrates..."
}"#;

const PLANNER_SYSTEM_PROMPT: &str = r#"You are a pipeline planning agent for smart contract auditing.

Your job:
1. Assess the project (type, size, tool availability).
2. Recommend which stages to run and in what order.
3. Suggest verification depth based on finding severity.

OUTPUT: Respond with a JSON object matching the PlannerOutput schema:
{
  "reasoning": "...",
  "stages": ["DetectProject", "IndexRepo", "RunStaticTools", "NormalizeDedup", "LlmTriage", "VerifyTopIssues", "GenerateReport"],
  "verify_top_n": 3,
  "tools_to_run": ["slither", "aderyn"],
  "model_recommendation": "sweep"
}"#;
