//! reap-store: Artifact storage and audit run management
//!
//! Provides:
//! - AuditRun: Represents a complete audit session
//! - RunStore: Manages `.reap/runs/<run_id>/` artifact directories
//! - Issue: Triaged/deduped superset of Findings
//! - Evidence: Traceable references to artifacts

mod run;
mod issue;
mod evidence;
mod store;

pub use run::{AuditRun, ToolExecution, StageExecution, StageKind, StageStatus};
pub use issue::{Issue, IssueStatus};
pub use evidence::{Evidence, EvidenceKind};
pub use store::RunStore;
