//! Pipeline definition and modes

use reap_store::StageKind;
use serde::{Deserialize, Serialize};

/// Pipeline mode determines which stages are run
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipelineMode {
    /// Fast mode: static tools only, no LLM
    Fast,

    /// Standard mode: static tools + LLM triage
    Standard,

    /// Deep mode: includes verification with Mythril/Echidna/PoCs
    Deep,

    /// Custom mode: user-specified stages
    Custom,
}

/// Pipeline configuration
#[derive(Debug, Clone)]
pub struct Pipeline {
    /// Pipeline mode
    pub mode: PipelineMode,

    /// Stages to execute (in order)
    pub stages: Vec<StageKind>,

    /// Whether to skip stages that have already completed (for resume)
    pub skip_completed: bool,

    /// Max number of top issues to verify in deep mode
    pub verify_top_n: usize,
}

impl Pipeline {
    /// Create a fast pipeline (no LLM)
    pub fn fast() -> Self {
        Self {
            mode: PipelineMode::Fast,
            stages: StageKind::fast_pipeline(),
            skip_completed: true,
            verify_top_n: 0,
        }
    }

    /// Create a standard pipeline (with LLM triage)
    pub fn standard() -> Self {
        Self {
            mode: PipelineMode::Standard,
            stages: StageKind::full_pipeline(),
            skip_completed: true,
            verify_top_n: 0,
        }
    }

    /// Create a deep pipeline (with verification)
    pub fn deep(verify_top_n: usize) -> Self {
        Self {
            mode: PipelineMode::Deep,
            stages: vec![
                StageKind::DetectProject,
                StageKind::IndexRepo,
                StageKind::RunStaticTools,
                StageKind::NormalizeDedup,
                StageKind::LlmTriage,
                StageKind::VerifyTopIssues,
                StageKind::GenerateReport,
            ],
            skip_completed: true,
            verify_top_n,
        }
    }

    /// Create a custom pipeline with specific stages
    pub fn custom(stages: Vec<StageKind>) -> Self {
        Self {
            mode: PipelineMode::Custom,
            stages,
            skip_completed: true,
            verify_top_n: 0,
        }
    }

    /// Disable skipping completed stages (force re-run)
    pub fn force_rerun(mut self) -> Self {
        self.skip_completed = false;
        self
    }
}

impl Default for Pipeline {
    fn default() -> Self {
        Self::standard()
    }
}

impl PipelineMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            PipelineMode::Fast => "fast",
            PipelineMode::Standard => "standard",
            PipelineMode::Deep => "deep",
            PipelineMode::Custom => "custom",
        }
    }
}
