//! Evidence types for traceable audit findings

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Evidence supporting an issue - must be traceable to artifacts
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence {
    /// Type of evidence
    pub kind: EvidenceKind,

    /// Reference to the artifact
    pub artifact_ref: ArtifactRef,

    /// Human-readable description
    pub description: Option<String>,

    /// Confidence this evidence provides (0.0 - 1.0)
    pub confidence_contribution: f32,
}

/// Types of evidence
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    /// Slice of source code
    CodeSlice {
        file: PathBuf,
        start_line: usize,
        end_line: usize,
    },

    /// Output from a security tool
    ToolOutput {
        tool: String,
        detector: Option<String>,
    },

    /// Path through the code graph
    GraphPath {
        from_node: String,
        to_node: String,
        path_type: String,
    },

    /// Reproducible test case
    TestRepro {
        test_file: PathBuf,
        test_name: String,
        passed: bool,
    },

    /// LLM reasoning (must still reference other evidence)
    LlmRationale {
        model: String,
        references: Vec<String>,
    },

    /// Symbolic execution trace
    SymbolicTrace { tool: String, trace_file: PathBuf },

    /// Fuzzer finding
    FuzzerFinding {
        fuzzer: String,
        corpus_file: Option<PathBuf>,
    },
}

/// Reference to an artifact file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRef {
    /// Path relative to run directory
    pub path: PathBuf,

    /// SHA256 hash for integrity
    pub hash: Option<String>,

    /// Byte offset range within the file (optional)
    pub offset_start: Option<u64>,
    pub offset_end: Option<u64>,

    /// Line range within the file (optional)
    pub line_start: Option<usize>,
    pub line_end: Option<usize>,
}

impl Evidence {
    /// Create evidence from a code slice
    pub fn code_slice(
        file: PathBuf,
        start_line: usize,
        end_line: usize,
        artifact_path: PathBuf,
    ) -> Self {
        Self {
            kind: EvidenceKind::CodeSlice {
                file,
                start_line,
                end_line,
            },
            artifact_ref: ArtifactRef::new(artifact_path).with_lines(start_line, end_line),
            description: None,
            confidence_contribution: 0.1,
        }
    }

    /// Create evidence from a tool output
    pub fn tool_output(
        tool: impl Into<String>,
        detector: Option<String>,
        artifact_path: PathBuf,
    ) -> Self {
        Self {
            kind: EvidenceKind::ToolOutput {
                tool: tool.into(),
                detector,
            },
            artifact_ref: ArtifactRef::new(artifact_path),
            description: None,
            confidence_contribution: 0.3,
        }
    }

    /// Create evidence from a test reproduction
    pub fn test_repro(test_file: PathBuf, test_name: impl Into<String>, passed: bool) -> Self {
        Self {
            kind: EvidenceKind::TestRepro {
                test_file: test_file.clone(),
                test_name: test_name.into(),
                passed,
            },
            artifact_ref: ArtifactRef::new(test_file),
            description: None,
            confidence_contribution: if passed { 0.5 } else { 0.1 },
        }
    }

    /// Create evidence from LLM reasoning
    pub fn llm_rationale(
        model: impl Into<String>,
        references: Vec<String>,
        artifact_path: PathBuf,
    ) -> Self {
        Self {
            kind: EvidenceKind::LlmRationale {
                model: model.into(),
                references,
            },
            artifact_ref: ArtifactRef::new(artifact_path),
            description: None,
            confidence_contribution: 0.1, // LLM rationale alone is weak evidence
        }
    }

    /// Add description
    pub fn with_description(mut self, desc: impl Into<String>) -> Self {
        self.description = Some(desc.into());
        self
    }

    /// Set confidence contribution
    pub fn with_confidence(mut self, confidence: f32) -> Self {
        self.confidence_contribution = confidence.clamp(0.0, 1.0);
        self
    }
}

impl ArtifactRef {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            hash: None,
            offset_start: None,
            offset_end: None,
            line_start: None,
            line_end: None,
        }
    }

    pub fn with_hash(mut self, hash: impl Into<String>) -> Self {
        self.hash = Some(hash.into());
        self
    }

    pub fn with_lines(mut self, start: usize, end: usize) -> Self {
        self.line_start = Some(start);
        self.line_end = Some(end);
        self
    }

    pub fn with_offsets(mut self, start: u64, end: u64) -> Self {
        self.offset_start = Some(start);
        self.offset_end = Some(end);
        self
    }
}

impl EvidenceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EvidenceKind::CodeSlice { .. } => "code_slice",
            EvidenceKind::ToolOutput { .. } => "tool_output",
            EvidenceKind::GraphPath { .. } => "graph_path",
            EvidenceKind::TestRepro { .. } => "test_repro",
            EvidenceKind::LlmRationale { .. } => "llm_rationale",
            EvidenceKind::SymbolicTrace { .. } => "symbolic_trace",
            EvidenceKind::FuzzerFinding { .. } => "fuzzer_finding",
        }
    }
}
