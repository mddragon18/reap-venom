use reap_core::Finding;
use serde::{Deserialize, Serialize};

use crate::{ChatHistory, LLMProvider};

/// Security-focused AI agent that can analyze and explain findings
pub struct SecurityAgent {
    provider: Box<dyn LLMProvider>,
    history: ChatHistory,
}

/// Actions the agent can take
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AgentAction {
    /// Run a security tool
    RunTool { name: String, args: Vec<String> },
    /// Analyze a file
    AnalyzeFile { path: String },
    /// Explain a finding
    ExplainFinding { finding_id: String },
    /// Generate a PoC test
    GeneratePoC { finding_id: String },
    /// Complete with a response
    Respond { content: String },
}

/// Result from agent execution
#[derive(Debug)]
pub struct AgentResult {
    pub response: String,
    pub actions_taken: Vec<AgentAction>,
    pub findings: Vec<Finding>,
}

const SYSTEM_PROMPT: &str = r#"You are reap-venom, an expert smart contract security analyst.

Your capabilities:
- Analyze Solidity code for vulnerabilities
- Explain security findings in detail
- Generate Foundry test cases to prove vulnerabilities
- Suggest fixes and best practices

When analyzing code:
1. Consider common vulnerability patterns (reentrancy, access control, etc.)
2. Look for business logic issues
3. Consider gas optimization opportunities
4. Check for best practice violations

Be direct and technical. Prioritize actionable insights over generic advice.
When you identify an issue, rate its severity: Critical, High, Medium, Low, Informational, or Gas.
"#;

impl SecurityAgent {
    pub fn new(provider: Box<dyn LLMProvider>) -> Self {
        Self {
            provider,
            history: ChatHistory::with_system(SYSTEM_PROMPT),
        }
    }

    /// Send a message and get a response
    pub async fn chat(&mut self, input: &str) -> anyhow::Result<String> {
        self.history.add_user(input);

        let response = self.provider.complete(&self.history).await?;
        let content = response.content.clone();

        self.history.add(response);

        Ok(content)
    }

    /// Explain a finding in detail
    pub async fn explain_finding(&mut self, finding: &Finding) -> anyhow::Result<String> {
        let prompt = format!(
            r#"Explain this security finding in detail:

**Title:** {}
**Severity:** {}
**Source:** {}
**File:** {}
**Line:** {}

**Description:**
{}

**Code:**
```solidity
{}
```

Please explain:
1. What is the vulnerability?
2. How could it be exploited?
3. What is the potential impact?
4. How should it be fixed?
"#,
            finding.title,
            finding.severity,
            finding.source,
            finding.file.display(),
            finding
                .line
                .map(|l| l.to_string())
                .unwrap_or_else(|| "N/A".to_string()),
            finding.description,
            finding.snippet.as_deref().unwrap_or("(no code snippet)"),
        );

        self.chat(&prompt).await
    }

    /// Generate a Foundry PoC test for a finding
    pub async fn generate_poc(
        &mut self,
        finding: &Finding,
        contract_code: &str,
    ) -> anyhow::Result<String> {
        let prompt = format!(
            r#"Generate a Foundry test case to prove this vulnerability:

**Finding:** {}
**Severity:** {}
**File:** {}

**Vulnerable Code:**
```solidity
{}
```

**Full Contract:**
```solidity
{}
```

Generate a complete Foundry test that:
1. Sets up the necessary state
2. Demonstrates the vulnerability
3. Shows the impact (e.g., stolen funds, broken invariants)
4. Uses proper assertions

Output only the Solidity test code.
"#,
            finding.title,
            finding.severity,
            finding.file.display(),
            finding.snippet.as_deref().unwrap_or("(see contract)"),
            contract_code,
        );

        self.chat(&prompt).await
    }

    /// Reset conversation history
    pub fn reset(&mut self) {
        self.history = ChatHistory::with_system(SYSTEM_PROMPT);
    }

    /// Get conversation length
    pub fn history_len(&self) -> usize {
        self.history.len()
    }
}
