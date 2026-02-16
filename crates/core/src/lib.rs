//! reap-core: Core types, configuration, and utilities for reap-venom

pub mod auth_store;
mod config;
mod error;
mod finding;
mod project;

pub use auth_store::AuthStore;
pub use config::{Config, LLMConfig, ToolsConfig};
pub use error::{Error, Result};
pub use finding::{Finding, FindingSource, Severity};
pub use project::{
    Contract, ContractKind, FunctionInfo, Project, ProjectType, StateMutability, Visibility,
};
