//! reap-store: Artifact storage and audit run management
//!
//! Provides:
//! - AuditRun: Represents a complete audit session
//! - RunStore: Manages `.reap/runs/<run_id>/` artifact directories
//! - Issue: Triaged/deduped superset of Findings
//! - Evidence: Traceable references to artifacts

mod evidence;
mod issue;
mod run;
mod store;

pub use evidence::{Evidence, EvidenceKind};
pub use issue::{Issue, IssueStatus};
pub use run::{AuditRun, StageExecution, StageKind, StageStatus, ToolExecution};
pub use store::RunStore;
