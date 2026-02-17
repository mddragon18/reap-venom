use async_trait::async_trait;
use reap_core::{Finding, FindingSource, Severity};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::runner::{ToolOutput, ToolRunner, command_exists, run_command};

/// Aderyn static analyzer integration
pub struct Aderyn {
    binary_path: PathBuf,
}

/// Aderyn JSON output structure
#[derive(Debug, Deserialize, Serialize)]
pub struct AderynResult {
    #[serde(default)]
    pub files_summary: FilesSummary,
    #[serde(default)]
    pub issue_count: IssueCount,
    #[serde(default)]
    pub high_issues: Issues,
    #[serde(default)]
    pub low_issues: Issues,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct FilesSummary {
    /// Aderyn >=0.1 uses total_source_units, older uses files_count
    #[serde(alias = "files_count", default)]
    pub total_source_units: usize,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct IssueCount {
    #[serde(default)]
    pub high: usize,
    #[serde(default)]
    pub low: usize,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct Issues {
    #[serde(default)]
    pub issues: Vec<AderynIssue>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AderynIssue {
    pub title: String,
    pub description: String,
    pub detector_name: String,
    #[serde(default)]
    pub instances: Vec<AderynInstance>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AderynInstance {
    pub contract_path: String,
    pub line_no: usize,
    pub src: Option<String>,
    pub src_char: Option<String>,
}

impl Aderyn {
    pub fn new() -> Self {
        Self {
            binary_path: PathBuf::from("aderyn"),
        }
    }

    pub fn with_path(path: PathBuf) -> Self {
        Self { binary_path: path }
    }

    fn parse_output(&self, stdout: &str) -> Vec<Finding> {
        let result: Result<AderynResult, _> = serde_json::from_str(stdout);

        match result {
            Ok(aderyn_result) => {
                let mut findings = Vec::new();

                // High severity issues
                for issue in aderyn_result.high_issues.issues {
                    findings.extend(self.issue_to_findings(issue, Severity::High));
                }

                // Low severity issues
                for issue in aderyn_result.low_issues.issues {
                    findings.extend(self.issue_to_findings(issue, Severity::Low));
                }

                findings
            }
            Err(_) => Vec::new(),
        }
    }

    fn issue_to_findings(&self, issue: AderynIssue, severity: Severity) -> Vec<Finding> {
        issue
            .instances
            .into_iter()
            .map(|instance| {
                Finding::new(
                    &issue.title,
                    &issue.description,
                    severity,
                    FindingSource::Aderyn {
                        rule: issue.detector_name.clone(),
                    },
                    PathBuf::from(&instance.contract_path),
                )
                .at_line(instance.line_no)
                .with_snippet(instance.src.unwrap_or_default())
                .with_confidence(0.85)
            })
            .collect()
    }
}

impl Default for Aderyn {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ToolRunner for Aderyn {
    fn name(&self) -> &str {
        "aderyn"
    }

    async fn is_available(&self) -> bool {
        command_exists(self.binary_path.to_str().unwrap_or("aderyn")).await
    }

    async fn run(&self, project_path: &Path) -> anyhow::Result<ToolOutput> {
        // Aderyn outputs to a file by default; use a temp JSON file and read it back
        let out_file = project_path.join(".reap-aderyn-report.json");
        let out_str = out_file.to_str().unwrap_or(".reap-aderyn-report.json");

        // First attempt: run Aderyn normally
        let (success, _stdout, stderr) = run_command(
            self.binary_path.to_str().unwrap_or("aderyn"),
            &["-o", out_str, "--skip-build", "."],
            project_path,
        )
        .await?;

        // If Aderyn crashed due to an unsupported EVM version in foundry.toml,
        // retry with FOUNDRY_EVM_VERSION=cancun to override the problematic config.
        let (success, stderr) = if !success
            && (stderr.contains("Unknown evm version") || stderr.contains("foundry config error"))
            && !out_file.exists()
        {
            let output =
                tokio::process::Command::new(self.binary_path.to_str().unwrap_or("aderyn"))
                    .args(["-o", out_str, "--skip-build", "."])
                    .current_dir(project_path)
                    .env("FOUNDRY_EVM_VERSION", "cancun")
                    .output()
                    .await?;

            (
                // Aderyn may still exit non-zero (e.g. version-parse bug at the end)
                // but as long as the report file exists, we have results.
                output.status.success(),
                String::from_utf8_lossy(&output.stderr).to_string(),
            )
        } else {
            (success, stderr)
        };

        let stdout = std::fs::read_to_string(&out_file).unwrap_or_default();
        // Clean up temp file
        let _ = std::fs::remove_file(&out_file);

        let findings = self.parse_output(&stdout);

        // Consider it a success if the report was produced (even if exit code was non-zero)
        let effective_success = success || !findings.is_empty();

        Ok(ToolOutput {
            success: effective_success,
            stdout,
            stderr,
            findings,
        })
    }

    async fn run_file(&self, file_path: &Path) -> anyhow::Result<ToolOutput> {
        let parent = file_path.parent().unwrap_or(Path::new("."));
        let out_file = parent.join(".reap-aderyn-report.json");
        let out_str = out_file.to_str().unwrap_or(".reap-aderyn-report.json");

        let (success, _stdout, stderr) = run_command(
            self.binary_path.to_str().unwrap_or("aderyn"),
            &[
                "-o",
                out_str,
                "--skip-build",
                file_path.to_str().unwrap_or("."),
            ],
            parent,
        )
        .await?;

        // Retry with EVM version override if needed
        let (success, stderr) = if !success
            && (stderr.contains("Unknown evm version") || stderr.contains("foundry config error"))
            && !out_file.exists()
        {
            let output =
                tokio::process::Command::new(self.binary_path.to_str().unwrap_or("aderyn"))
                    .args([
                        "-o",
                        out_str,
                        "--skip-build",
                        file_path.to_str().unwrap_or("."),
                    ])
                    .current_dir(parent)
                    .env("FOUNDRY_EVM_VERSION", "cancun")
                    .output()
                    .await?;

            (
                output.status.success(),
                String::from_utf8_lossy(&output.stderr).to_string(),
            )
        } else {
            (success, stderr)
        };

        let stdout = std::fs::read_to_string(&out_file).unwrap_or_default();
        let _ = std::fs::remove_file(&out_file);

        let findings = self.parse_output(&stdout);
        let effective_success = success || !findings.is_empty();

        Ok(ToolOutput {
            success: effective_success,
            stdout,
            stderr,
            findings,
        })
    }
}
