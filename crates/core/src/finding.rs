use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

/// A security finding from analysis
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    /// Unique identifier
    pub id: Uuid,

    /// Finding title
    pub title: String,

    /// Detailed description
    pub description: String,

    /// Severity level
    pub severity: Severity,

    /// Source tool or analysis that found it
    pub source: FindingSource,

    /// File where the issue was found
    pub file: PathBuf,

    /// Line number (if applicable)
    pub line: Option<usize>,

    /// Column number (if applicable)
    pub column: Option<usize>,

    /// Code snippet showing the issue
    pub snippet: Option<String>,

    /// Suggested fix
    pub suggestion: Option<String>,

    /// CWE ID if applicable
    pub cwe: Option<String>,

    /// Confidence level (0.0 - 1.0)
    pub confidence: f32,

    /// AI-enhanced explanation
    pub ai_explanation: Option<String>,

    /// Whether this finding has been triaged
    pub triaged: bool,

    /// User notes
    pub notes: Option<String>,

    /// When the finding was created
    pub created_at: DateTime<Utc>,
}

/// Severity levels for findings
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
    Informational,
    Gas,
}

/// Source of the finding
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FindingSource {
    /// Slither static analyzer
    Slither { detector: String },
    /// Aderyn static analyzer
    Aderyn { rule: String },
    /// Mythril symbolic execution
    Mythril { swc: String },
    /// Custom reap-venom analysis
    ReapVenom { check: String },
    /// AI-generated finding
    AI { model: String },
    /// Manual finding
    Manual,
}

impl Finding {
    /// Create a new finding
    pub fn new(
        title: impl Into<String>,
        description: impl Into<String>,
        severity: Severity,
        source: FindingSource,
        file: PathBuf,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            description: description.into(),
            severity,
            source,
            file,
            line: None,
            column: None,
            snippet: None,
            suggestion: None,
            cwe: None,
            confidence: 1.0,
            ai_explanation: None,
            triaged: false,
            notes: None,
            created_at: Utc::now(),
        }
    }

    /// Set line number
    pub fn at_line(mut self, line: usize) -> Self {
        self.line = Some(line);
        self
    }

    /// Set code snippet
    pub fn with_snippet(mut self, snippet: impl Into<String>) -> Self {
        self.snippet = Some(snippet.into());
        self
    }

    /// Set suggestion
    pub fn with_suggestion(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }

    /// Set CWE
    pub fn with_cwe(mut self, cwe: impl Into<String>) -> Self {
        self.cwe = Some(cwe.into());
        self
    }

    /// Set confidence
    pub fn with_confidence(mut self, confidence: f32) -> Self {
        self.confidence = confidence.clamp(0.0, 1.0);
        self
    }
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Critical => "Critical",
            Severity::High => "High",
            Severity::Medium => "Medium",
            Severity::Low => "Low",
            Severity::Informational => "Info",
            Severity::Gas => "Gas",
        }
    }

    pub fn color(&self) -> &'static str {
        match self {
            Severity::Critical => "red",
            Severity::High => "red",
            Severity::Medium => "yellow",
            Severity::Low => "blue",
            Severity::Informational => "cyan",
            Severity::Gas => "green",
        }
    }
}

impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl std::fmt::Display for FindingSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FindingSource::Slither { detector } => write!(f, "Slither:{}", detector),
            FindingSource::Aderyn { rule } => write!(f, "Aderyn:{}", rule),
            FindingSource::Mythril { swc } => write!(f, "Mythril:SWC-{}", swc),
            FindingSource::ReapVenom { check } => write!(f, "ReapVenom:{}", check),
            FindingSource::AI { model } => write!(f, "AI:{}", model),
            FindingSource::Manual => write!(f, "Manual"),
        }
    }
}
