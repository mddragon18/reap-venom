//! Stage trait and context

use async_trait::async_trait;
use std::path::PathBuf;

use reap_core::{Config, Finding, Project};
use reap_store::{AuditRun, Issue, RunStore, StageKind};

/// Result of a stage execution
#[derive(Debug)]
pub struct StageResult {
    /// Whether the stage succeeded
    pub success: bool,
    
    /// Artifacts produced (relative paths)
    pub artifacts: Vec<String>,
    
    /// Findings discovered (for tool stages)
    pub findings: Vec<Finding>,
    
    /// Issues created (for triage stages)
    pub issues: Vec<Issue>,
    
    /// Error message if failed
    pub error: Option<String>,
    
    /// Summary for logging
    pub summary: String,
    
    /// If true, findings replace accumulated findings (used by normalize/dedupe)
    pub replaces_findings: bool,
    /// If true, issues replace accumulated issues (used by verify stage)
    pub replaces_issues: bool,
}

impl StageResult {
    pub fn success(summary: impl Into<String>) -> Self {
        Self {
            success: true,
            artifacts: Vec::new(),
            findings: Vec::new(),
            issues: Vec::new(),
            error: None,
            summary: summary.into(),
            replaces_findings: false,
            replaces_issues: false,
        }
    }
    
    pub fn failure(error: impl Into<String>) -> Self {
        let error = error.into();
        Self {
            success: false,
            artifacts: Vec::new(),
            findings: Vec::new(),
            issues: Vec::new(),
            error: Some(error.clone()),
            summary: format!("Failed: {}", error),
            replaces_findings: false,
            replaces_issues: false,
        }
    }
    
    pub fn with_artifacts(mut self, artifacts: Vec<String>) -> Self {
        self.artifacts = artifacts;
        self
    }
    
    pub fn with_findings(mut self, findings: Vec<Finding>) -> Self {
        self.findings = findings;
        self
    }
    
    pub fn with_issues(mut self, issues: Vec<Issue>) -> Self {
        self.issues = issues;
        self
    }
    
    /// Mark that these findings should replace (not extend) accumulated findings
    pub fn replacing_findings(mut self) -> Self {
        self.replaces_findings = true;
        self
    }

    /// Mark that these issues should replace (not extend) accumulated issues
    pub fn replacing_issues(mut self) -> Self {
        self.replaces_issues = true;
        self
    }
}

/// Context passed to each stage
pub struct StageContext<'a> {
    /// The audit run
    pub run: &'a mut AuditRun,
    
    /// Run store for artifact management
    pub store: &'a RunStore,
    
    /// Project information
    pub project: &'a Project,
    
    /// Configuration
    pub config: &'a Config,
    
    /// Accumulated findings from previous stages
    pub findings: Vec<Finding>,
    
    /// Accumulated issues from previous stages  
    pub issues: Vec<Issue>,
    
    /// LLM provider (available for LLM-based stages)
    pub llm_provider: Option<&'a dyn reap_llm::LLMProvider>,

    /// Number of top issues to verify (from pipeline config)
    pub verify_top_n: usize,
}

impl<'a> StageContext<'a> {
    /// Get the stage directory for saving artifacts
    pub fn stage_dir(&self, stage: StageKind) -> anyhow::Result<PathBuf> {
        self.store.stage_dir(self.run.run_id, stage.as_str())
    }
    
    /// Get a tool directory within a stage
    pub fn tool_dir(&self, stage: StageKind, tool: &str) -> anyhow::Result<PathBuf> {
        self.store.tool_dir(self.run.run_id, stage.as_str(), tool)
    }
    
    /// Save an artifact and return its relative path
    pub fn save_artifact(&self, relative_path: &str, content: &str) -> anyhow::Result<String> {
        self.store.save_artifact(self.run.run_id, relative_path, content)?;
        Ok(relative_path.to_string())
    }
}

/// Trait for stage implementations
#[async_trait]
pub trait Stage: Send + Sync {
    /// Which stage this implements
    fn kind(&self) -> StageKind;
    
    /// Execute the stage
    async fn execute(&self, ctx: &mut StageContext<'_>) -> anyhow::Result<StageResult>;
    
    /// Check if this stage can be skipped (e.g., already has valid artifacts)
    fn can_skip(&self, ctx: &StageContext<'_>) -> bool {
        ctx.run.stage_completed(self.kind())
    }
}
