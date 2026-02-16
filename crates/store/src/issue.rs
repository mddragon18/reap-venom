//! Issue type - triaged/deduped superset of Findings

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

use crate::Evidence;
use reap_core::Severity;

/// An Issue is a triaged, deduplicated finding ready for reporting
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Issue {
    /// Unique issue identifier
    pub issue_id: Uuid,

    /// Issue title
    pub title: String,

    /// Detailed description
    pub description: String,

    /// Severity level
    pub severity: Severity,

    /// Confidence score (0.0 - 1.0)
    pub confidence: f32,

    /// Current status
    pub status: IssueStatus,

    /// Evidence supporting this issue
    pub evidence: Vec<Evidence>,

    /// Related finding IDs (from tools)
    pub related_findings: Vec<Uuid>,

    /// Affected files
    pub affected_files: Vec<PathBuf>,

    /// Primary location (file:line)
    pub primary_location: Option<Location>,

    /// Recommendations for fixing
    pub recommendations: Vec<String>,

    /// CWE ID if applicable
    pub cwe: Option<String>,

    /// Tags for categorization
    pub tags: Vec<String>,

    /// User notes
    pub notes: Option<String>,

    /// When created
    pub created_at: DateTime<Utc>,

    /// When last updated
    pub updated_at: DateTime<Utc>,
}

/// Issue status for triage workflow
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatus {
    /// Newly identified, needs review
    Open,

    /// Likely a false positive
    LikelyFp,

    /// Confirmed as valid issue
    Confirmed,

    /// Has been fixed
    Fixed,

    /// Accepted risk, won't fix
    WontFix,

    /// Needs more investigation
    NeedsReview,
}

/// Code location
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Location {
    pub file: PathBuf,
    pub line: usize,
    pub column: Option<usize>,
    pub end_line: Option<usize>,
    pub end_column: Option<usize>,
}

impl Issue {
    /// Create a new issue
    pub fn new(
        title: impl Into<String>,
        description: impl Into<String>,
        severity: Severity,
    ) -> Self {
        let now = Utc::now();
        Self {
            issue_id: Uuid::new_v4(),
            title: title.into(),
            description: description.into(),
            severity,
            confidence: 0.5,
            status: IssueStatus::Open,
            evidence: Vec::new(),
            related_findings: Vec::new(),
            affected_files: Vec::new(),
            primary_location: None,
            recommendations: Vec::new(),
            cwe: None,
            tags: Vec::new(),
            notes: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// Set confidence
    pub fn with_confidence(mut self, confidence: f32) -> Self {
        self.confidence = confidence.clamp(0.0, 1.0);
        self
    }

    /// Add evidence
    pub fn add_evidence(&mut self, evidence: Evidence) {
        self.evidence.push(evidence);
        self.updated_at = Utc::now();
    }

    /// Add a related finding ID
    pub fn add_related_finding(&mut self, finding_id: Uuid) {
        if !self.related_findings.contains(&finding_id) {
            self.related_findings.push(finding_id);
            self.updated_at = Utc::now();
        }
    }

    /// Set primary location
    pub fn at_location(mut self, file: PathBuf, line: usize) -> Self {
        self.primary_location = Some(Location {
            file: file.clone(),
            line,
            column: None,
            end_line: None,
            end_column: None,
        });
        if !self.affected_files.contains(&file) {
            self.affected_files.push(file);
        }
        self
    }

    /// Add a recommendation
    pub fn add_recommendation(&mut self, rec: impl Into<String>) {
        self.recommendations.push(rec.into());
        self.updated_at = Utc::now();
    }

    /// Set CWE
    pub fn with_cwe(mut self, cwe: impl Into<String>) -> Self {
        self.cwe = Some(cwe.into());
        self
    }

    /// Add tag
    pub fn add_tag(&mut self, tag: impl Into<String>) {
        self.tags.push(tag.into());
        self.updated_at = Utc::now();
    }

    /// Update status
    pub fn set_status(&mut self, status: IssueStatus) {
        self.status = status;
        self.updated_at = Utc::now();
    }

    /// Update confidence based on verification results
    ///
    /// Adjustments:
    /// - +0.2 if ≥2 independent tools agree
    /// - +0.3 if PoC test reproduces
    /// - -0.2 if tool output lacks valid source mapping
    pub fn adjust_confidence(&mut self, delta: f32, reason: &str) {
        self.confidence = (self.confidence + delta).clamp(0.0, 1.0);
        self.add_tag(format!("confidence_adj: {} ({})", delta, reason));
    }
}

impl IssueStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            IssueStatus::Open => "open",
            IssueStatus::LikelyFp => "likely_fp",
            IssueStatus::Confirmed => "confirmed",
            IssueStatus::Fixed => "fixed",
            IssueStatus::WontFix => "wont_fix",
            IssueStatus::NeedsReview => "needs_review",
        }
    }

    pub fn is_actionable(&self) -> bool {
        matches!(
            self,
            IssueStatus::Open | IssueStatus::Confirmed | IssueStatus::NeedsReview
        )
    }
}

impl std::fmt::Display for IssueStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl Location {
    pub fn new(file: PathBuf, line: usize) -> Self {
        Self {
            file,
            line,
            column: None,
            end_line: None,
            end_column: None,
        }
    }

    pub fn with_range(mut self, end_line: usize) -> Self {
        self.end_line = Some(end_line);
        self
    }
}
