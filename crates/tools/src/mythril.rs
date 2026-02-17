//! Mythril symbolic execution integration

use async_trait::async_trait;
use reap_core::{Finding, FindingSource, Severity};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::runner::{ToolOutput, ToolRunner, command_exists, run_command};

/// Mythril symbolic execution tool
pub struct Mythril {
    binary_path: PathBuf,
    /// Max execution time per contract in seconds
    timeout_secs: u64,
    /// Max transaction depth
    max_depth: u32,
}

/// Mythril JSON output structure
#[derive(Debug, Deserialize, Serialize)]
pub struct MythrilResult {
    pub success: bool,
    pub error: Option<String>,
    pub issues: Vec<MythrilIssue>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MythrilIssue {
    pub title: String,
    pub description: String,
    pub severity: String,
    #[serde(rename = "swc-id")]
    pub swc_id: Option<String>,
    pub filename: Option<String>,
    pub lineno: Option<usize>,
    pub code: Option<String>,
}

impl Mythril {
    pub fn new() -> Self {
        Self {
            binary_path: PathBuf::from("myth"),
            timeout_secs: 120,
            max_depth: 12,
        }
    }

    pub fn with_path(path: PathBuf) -> Self {
        Self {
            binary_path: path,
            ..Self::new()
        }
    }

    pub fn with_timeout(mut self, secs: u64) -> Self {
        self.timeout_secs = secs;
        self
    }

    pub fn with_max_depth(mut self, depth: u32) -> Self {
        self.max_depth = depth;
        self
    }

    fn parse_output(&self, stdout: &str) -> Vec<Finding> {
        // Mythril outputs JSON with --json flag
        let result: Result<MythrilResult, _> = serde_json::from_str(stdout);

        match result {
            Ok(mythril_result) => mythril_result
                .issues
                .into_iter()
                .map(|issue| self.issue_to_finding(issue))
                .collect(),
            Err(_) => {
                // Try parsing as a list of issues directly
                let issues: Result<Vec<MythrilIssue>, _> = serde_json::from_str(stdout);
                match issues {
                    Ok(issues) => issues
                        .into_iter()
                        .map(|i| self.issue_to_finding(i))
                        .collect(),
                    Err(_) => Vec::new(),
                }
            }
        }
    }

    fn issue_to_finding(&self, issue: MythrilIssue) -> Finding {
        let severity = match issue.severity.to_lowercase().as_str() {
            "high" => Severity::High,
            "medium" => Severity::Medium,
            "low" => Severity::Low,
            _ => Severity::Informational,
        };

        let file = issue
            .filename
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("unknown"));

        let swc = issue.swc_id.clone().unwrap_or_default();

        let mut finding = Finding::new(
            &issue.title,
            &issue.description,
            severity,
            FindingSource::Mythril { swc },
            file,
        )
        .with_confidence(0.8); // Mythril is generally reliable when it reports

        if let Some(line) = issue.lineno {
            finding = finding.at_line(line);
        }

        if let Some(code) = issue.code {
            finding.snippet = Some(code);
        }

        finding
    }
}

impl Default for Mythril {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ToolRunner for Mythril {
    fn name(&self) -> &str {
        "mythril"
    }

    async fn is_available(&self) -> bool {
        command_exists(self.binary_path.to_str().unwrap_or("myth")).await
    }

    async fn run(&self, project_path: &Path) -> anyhow::Result<ToolOutput> {
        // Mythril analyzes individual files, so we find .sol files and analyze them
        // For project-level, we use `myth analyze` with project root
        let (success, stdout, stderr) = run_command(
            self.binary_path.to_str().unwrap_or("myth"),
            &[
                "analyze",
                ".",
                "--json",
                "--execution-timeout",
                &self.timeout_secs.to_string(),
                "--max-depth",
                &self.max_depth.to_string(),
            ],
            project_path,
        )
        .await?;

        let findings = self.parse_output(&stdout);

        Ok(ToolOutput {
            success,
            stdout,
            stderr,
            findings,
        })
    }

    async fn run_file(&self, file_path: &Path) -> anyhow::Result<ToolOutput> {
        let parent = file_path.parent().unwrap_or(Path::new("."));
        let (success, stdout, stderr) = run_command(
            self.binary_path.to_str().unwrap_or("myth"),
            &[
                "analyze",
                file_path.to_str().unwrap_or("."),
                "--json",
                "--execution-timeout",
                &self.timeout_secs.to_string(),
                "--max-depth",
                &self.max_depth.to_string(),
            ],
            parent,
        )
        .await?;

        let findings = self.parse_output(&stdout);

        Ok(ToolOutput {
            success,
            stdout,
            stderr,
            findings,
        })
    }
}
