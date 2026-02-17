//! reap-orchestrator: Pipeline orchestration for audit runs
//!
//! Provides:
//! - Pipeline: Defines the sequence of stages to execute
//! - Executor: Runs stages with caching, resumability, and artifact storage
//! - Stage handlers for each pipeline stage

mod executor;
mod normalize;
mod pipeline;
mod stages;

pub use executor::{ExecutorConfig, PipelineBuilder, PipelineExecutor};
pub use normalize::{FindingCluster, dedupe_findings, normalize_findings};
pub use pipeline::{Pipeline, PipelineMode};
pub use stages::{Stage, StageContext, StageResult};
