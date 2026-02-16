//! reap-orchestrator: Pipeline orchestration for audit runs
//!
//! Provides:
//! - Pipeline: Defines the sequence of stages to execute
//! - Executor: Runs stages with caching, resumability, and artifact storage
//! - Stage handlers for each pipeline stage

mod pipeline;
mod executor;
mod stages;
mod normalize;

pub use pipeline::{Pipeline, PipelineMode};
pub use executor::{PipelineExecutor, ExecutorConfig, PipelineBuilder};
pub use stages::{Stage, StageContext, StageResult};
pub use normalize::{normalize_findings, dedupe_findings, FindingCluster};
