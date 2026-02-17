//! Foundry (forge) integration for test execution and PoC verification

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::runner::{ToolOutput, ToolRunner, command_exists, run_command};

/// Foundry forge runner
pub struct Foundry {
    binary_path: PathBuf,
    /// Timeout per test run in seconds
    timeout_secs: u64,
}

/// Forge test result (from `forge test --json`)
#[derive(Debug, Deserialize, Serialize)]
pub struct ForgeTestResult {
    #[serde(flatten)]
    pub suites: std::collections::HashMap<String, ForgeTestSuite>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ForgeTestSuite {
    pub test_results: std::collections::HashMap<String, ForgeTest>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ForgeTest {
    pub status: String, // "Success", "Failure", "Skipped"
    pub reason: Option<String>,
    pub decoded_logs: Vec<String>,
    pub gas_used: Option<u64>,
}

/// Summary of a forge test run
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgeRunSummary {
    pub total_tests: usize,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub test_details: Vec<ForgeTestDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgeTestDetail {
    pub suite: String,
    pub test_name: String,
    pub status: String,
    pub reason: Option<String>,
}

impl Foundry {
    pub fn new() -> Self {
        Self {
            binary_path: PathBuf::from("forge"),
            timeout_secs: 120,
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

    /// Run forge test on the project and return a structured summary
    pub async fn run_tests(
        &self,
        project_path: &Path,
    ) -> anyhow::Result<(ToolOutput, ForgeRunSummary)> {
        let output = self.run(project_path).await?;
        let summary = self.parse_test_output(&output.stdout);
        Ok((output, summary))
    }

    /// Run a specific test file
    pub async fn run_test_file(
        &self,
        project_path: &Path,
        test_file: &str,
    ) -> anyhow::Result<(ToolOutput, ForgeRunSummary)> {
        let (success, stdout, stderr) = run_command(
            self.binary_path.to_str().unwrap_or("forge"),
            &["test", "--match-path", test_file, "--json", "-v"],
            project_path,
        )
        .await?;

        let findings = Vec::new(); // Forge tests don't produce findings directly
        let summary = self.parse_test_output(&stdout);

        Ok((
            ToolOutput {
                success,
                stdout,
                stderr,
                findings,
            },
            summary,
        ))
    }

    /// Write a PoC test file and run it
    pub async fn run_poc(
        &self,
        project_path: &Path,
        test_path: &str,
        test_code: &str,
    ) -> anyhow::Result<(ToolOutput, ForgeRunSummary)> {
        // Write the test file
        let full_path = project_path.join(test_path);
        if let Some(parent) = full_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&full_path, test_code)?;

        // Run the specific test
        self.run_test_file(project_path, test_path).await
    }

    /// Build the project with forge
    pub async fn build(&self, project_path: &Path) -> anyhow::Result<ToolOutput> {
        let (success, stdout, stderr) = run_command(
            self.binary_path.to_str().unwrap_or("forge"),
            &["build"],
            project_path,
        )
        .await?;

        Ok(ToolOutput {
            success,
            stdout,
            stderr,
            findings: Vec::new(),
        })
    }

    fn parse_test_output(&self, stdout: &str) -> ForgeRunSummary {
        let mut summary = ForgeRunSummary {
            total_tests: 0,
            passed: 0,
            failed: 0,
            skipped: 0,
            test_details: Vec::new(),
        };

        // Try to parse JSON output
        if let Ok(result) = serde_json::from_str::<ForgeTestResult>(stdout) {
            for (suite_name, suite) in &result.suites {
                for (test_name, test) in &suite.test_results {
                    summary.total_tests += 1;
                    match test.status.as_str() {
                        "Success" => summary.passed += 1,
                        "Failure" => summary.failed += 1,
                        "Skipped" => summary.skipped += 1,
                        _ => {}
                    }
                    summary.test_details.push(ForgeTestDetail {
                        suite: suite_name.clone(),
                        test_name: test_name.clone(),
                        status: test.status.clone(),
                        reason: test.reason.clone(),
                    });
                }
            }
        }

        summary
    }
}

impl Default for Foundry {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ToolRunner for Foundry {
    fn name(&self) -> &str {
        "foundry"
    }

    async fn is_available(&self) -> bool {
        command_exists(self.binary_path.to_str().unwrap_or("forge")).await
    }

    async fn run(&self, project_path: &Path) -> anyhow::Result<ToolOutput> {
        let (success, stdout, stderr) = run_command(
            self.binary_path.to_str().unwrap_or("forge"),
            &["test", "--json", "-v"],
            project_path,
        )
        .await?;

        Ok(ToolOutput {
            success,
            stdout,
            stderr,
            findings: Vec::new(), // Forge tests don't produce findings
        })
    }

    async fn run_file(&self, file_path: &Path) -> anyhow::Result<ToolOutput> {
        let parent = file_path.parent().unwrap_or(Path::new("."));
        let file_name = file_path.file_name().and_then(|n| n.to_str()).unwrap_or("");

        let (success, stdout, stderr) = run_command(
            self.binary_path.to_str().unwrap_or("forge"),
            &["test", "--match-path", file_name, "--json", "-v"],
            parent,
        )
        .await?;

        Ok(ToolOutput {
            success,
            stdout,
            stderr,
            findings: Vec::new(),
        })
    }
}
