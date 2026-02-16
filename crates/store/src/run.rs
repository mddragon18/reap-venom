//! AuditRun and related types for tracking audit sessions

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use uuid::Uuid;

/// Represents a complete audit run session
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRun {
    /// Unique run identifier
    pub run_id: Uuid,

    /// Project root path
    pub project_root: PathBuf,

    /// When the run was created
    pub created_at: DateTime<Utc>,

    /// When the run was last updated
    pub updated_at: DateTime<Utc>,

    /// Snapshot of the configuration used
    pub config_snapshot: ConfigSnapshot,

    /// Tool versions detected/used
    pub tool_versions: HashMap<String, String>,

    /// Stage executions in order
    pub stages: Vec<StageExecution>,

    /// Whether the run completed successfully
    pub completed: bool,

    /// Error message if run failed
    pub error: Option<String>,
}

/// Snapshot of config at run time for reproducibility
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ConfigSnapshot {
    /// LLM provider name
    pub provider: String,

    /// Model name
    pub model: String,

    /// Tool paths
    pub tool_paths: HashMap<String, PathBuf>,

    /// Any budget limits
    pub budget: Option<BudgetConfig>,
}

/// Budget configuration for LLM calls
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetConfig {
    /// Max LLM API calls
    pub max_calls: Option<u32>,

    /// Max tokens to use
    pub max_tokens: Option<u32>,

    /// Max cost in USD (if tracked)
    pub max_cost_usd: Option<f64>,
}

/// A stage execution record
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageExecution {
    /// Which stage
    pub stage: StageKind,

    /// Status
    pub status: StageStatus,

    /// When started
    pub started_at: DateTime<Utc>,

    /// When ended (if finished)
    pub ended_at: Option<DateTime<Utc>>,

    /// Duration in milliseconds
    pub duration_ms: Option<u64>,

    /// Artifacts produced (relative paths under run dir)
    pub artifacts: Vec<String>,

    /// Error message if failed
    pub error: Option<String>,

    /// Tool executions within this stage
    pub tool_executions: Vec<ToolExecution>,
}

/// The stages in the audit pipeline
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageKind {
    /// Detect project type and structure
    DetectProject,

    /// Index repository files
    IndexRepo,

    /// Build code graph (imports, calls, etc.)
    BuildGraph,

    /// Run static analysis tools
    RunStaticTools,

    /// Normalize and deduplicate findings
    NormalizeDedup,

    /// LLM triage of findings into issues
    LlmTriage,

    /// Verify top issues with additional tools
    VerifyTopIssues,

    /// Generate final report
    GenerateReport,
}

impl StageKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            StageKind::DetectProject => "detect_project",
            StageKind::IndexRepo => "index_repo",
            StageKind::BuildGraph => "build_graph",
            StageKind::RunStaticTools => "run_static_tools",
            StageKind::NormalizeDedup => "normalize_dedup",
            StageKind::LlmTriage => "llm_triage",
            StageKind::VerifyTopIssues => "verify_top_issues",
            StageKind::GenerateReport => "generate_report",
        }
    }

    /// Get the ordered list of stages for a full audit
    pub fn full_pipeline() -> Vec<StageKind> {
        vec![
            StageKind::DetectProject,
            StageKind::IndexRepo,
            StageKind::RunStaticTools,
            StageKind::NormalizeDedup,
            StageKind::LlmTriage,
            StageKind::GenerateReport,
        ]
    }

    /// Get stages for fast mode (no LLM, no verification)
    pub fn fast_pipeline() -> Vec<StageKind> {
        vec![
            StageKind::DetectProject,
            StageKind::IndexRepo,
            StageKind::RunStaticTools,
            StageKind::NormalizeDedup,
        ]
    }
}

/// Status of a stage execution
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Skipped,
}

/// Record of a tool execution
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolExecution {
    /// Tool name
    pub tool: String,

    /// Command line arguments
    pub args: Vec<String>,

    /// Working directory
    pub cwd: PathBuf,

    /// When started
    pub started_at: DateTime<Utc>,

    /// When ended
    pub ended_at: Option<DateTime<Utc>>,

    /// Duration in milliseconds
    pub duration_ms: Option<u64>,

    /// Exit code
    pub exit_code: Option<i32>,

    /// Path to stdout artifact (relative to run dir)
    pub stdout_path: Option<String>,

    /// Path to stderr artifact (relative to run dir)
    pub stderr_path: Option<String>,

    /// Path to raw JSON output if applicable
    pub raw_json_path: Option<String>,

    /// Resource limits applied
    pub resource_limits: Option<ResourceLimits>,
}

/// Resource limits for tool execution
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceLimits {
    /// Timeout in seconds
    pub timeout_secs: Option<u64>,

    /// Max memory in MB
    pub max_memory_mb: Option<u64>,
}

impl AuditRun {
    /// Create a new audit run
    pub fn new(project_root: PathBuf) -> Self {
        let now = Utc::now();
        Self {
            run_id: Uuid::new_v4(),
            project_root,
            created_at: now,
            updated_at: now,
            config_snapshot: ConfigSnapshot::default(),
            tool_versions: HashMap::new(),
            stages: Vec::new(),
            completed: false,
            error: None,
        }
    }

    /// Create with a specific run ID (for resuming)
    pub fn with_id(run_id: Uuid, project_root: PathBuf) -> Self {
        let mut run = Self::new(project_root);
        run.run_id = run_id;
        run
    }

    /// Add a stage execution
    pub fn add_stage(&mut self, stage: StageExecution) {
        self.stages.push(stage);
        self.updated_at = Utc::now();
    }

    /// Get the current/last stage
    pub fn current_stage(&self) -> Option<&StageExecution> {
        self.stages.last()
    }

    /// Check if a stage has been completed
    pub fn stage_completed(&self, kind: StageKind) -> bool {
        self.stages
            .iter()
            .any(|s| s.stage == kind && s.status == StageStatus::Completed)
    }

    /// Mark the run as completed
    pub fn complete(&mut self) {
        self.completed = true;
        self.updated_at = Utc::now();
    }

    /// Mark the run as failed
    pub fn fail(&mut self, error: impl Into<String>) {
        self.error = Some(error.into());
        self.updated_at = Utc::now();
    }
}

impl StageExecution {
    /// Create a new stage execution (status = Pending)
    pub fn new(stage: StageKind) -> Self {
        Self {
            stage,
            status: StageStatus::Pending,
            started_at: Utc::now(),
            ended_at: None,
            duration_ms: None,
            artifacts: Vec::new(),
            error: None,
            tool_executions: Vec::new(),
        }
    }

    /// Mark as running
    pub fn start(&mut self) {
        self.status = StageStatus::Running;
        self.started_at = Utc::now();
    }

    /// Mark as completed
    pub fn complete(&mut self) {
        self.status = StageStatus::Completed;
        let now = Utc::now();
        self.ended_at = Some(now);
        self.duration_ms = Some((now - self.started_at).num_milliseconds() as u64);
    }

    /// Mark as failed
    pub fn fail(&mut self, error: impl Into<String>) {
        self.status = StageStatus::Failed;
        self.error = Some(error.into());
        let now = Utc::now();
        self.ended_at = Some(now);
        self.duration_ms = Some((now - self.started_at).num_milliseconds() as u64);
    }

    /// Add an artifact path
    pub fn add_artifact(&mut self, path: impl Into<String>) {
        self.artifacts.push(path.into());
    }

    /// Add a tool execution
    pub fn add_tool_execution(&mut self, exec: ToolExecution) {
        self.tool_executions.push(exec);
    }
}

impl ToolExecution {
    /// Create a new tool execution record
    pub fn new(tool: impl Into<String>, args: Vec<String>, cwd: PathBuf) -> Self {
        Self {
            tool: tool.into(),
            args,
            cwd,
            started_at: Utc::now(),
            ended_at: None,
            duration_ms: None,
            exit_code: None,
            stdout_path: None,
            stderr_path: None,
            raw_json_path: None,
            resource_limits: None,
        }
    }

    /// Mark as finished
    pub fn finish(&mut self, exit_code: i32) {
        self.exit_code = Some(exit_code);
        let now = Utc::now();
        self.ended_at = Some(now);
        self.duration_ms = Some((now - self.started_at).num_milliseconds() as u64);
    }
}
