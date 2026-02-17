use async_trait::async_trait;
use reap_core::{Finding, FindingSource, Severity};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::runner::{ToolOutput, ToolRunner, command_exists, run_command};

/// Slither static analyzer integration
pub struct Slither {
    binary_path: PathBuf,
}

/// Slither JSON output structure
#[derive(Debug, Deserialize, Serialize)]
pub struct SlitherResult {
    pub success: bool,
    pub error: Option<String>,
    pub results: Option<SlitherResults>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SlitherResults {
    #[serde(default)]
    pub detectors: Vec<SlitherDetector>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SlitherDetector {
    pub check: String,
    pub impact: String,
    pub confidence: String,
    pub description: String,
    pub elements: Vec<SlitherElement>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SlitherElement {
    #[serde(rename = "type")]
    pub element_type: String,
    pub name: String,
    pub source_mapping: Option<SlitherSourceMapping>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SlitherSourceMapping {
    pub filename_relative: Option<String>,
    pub lines: Vec<usize>,
}

impl Slither {
    pub fn new() -> Self {
        Self {
            binary_path: Self::detect_binary().unwrap_or_else(|| PathBuf::from("slither")),
        }
    }

    pub fn with_path(path: PathBuf) -> Self {
        Self { binary_path: path }
    }

    /// Try to find slither in common locations
    fn detect_binary() -> Option<PathBuf> {
        // Check common virtualenv / pipx locations
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            let candidates = [
                home.join("slither-venv/bin/slither"),
                home.join(".local/bin/slither"),
                home.join(".local/pipx/venvs/slither-analyzer/bin/slither"),
            ];
            for candidate in &candidates {
                if candidate.exists() {
                    return Some(candidate.clone());
                }
            }
        }
        None
    }

    /// Get the binary path for debugging
    pub fn binary_path(&self) -> &Path {
        &self.binary_path
    }

    fn parse_output(&self, stdout: &str) -> Vec<Finding> {
        let result: Result<SlitherResult, _> = serde_json::from_str(stdout);

        match result {
            Ok(slither_result) => slither_result
                .results
                .map(|r| r.detectors)
                .unwrap_or_default()
                .into_iter()
                .map(|d| self.detector_to_finding(d))
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    fn detector_to_finding(&self, detector: SlitherDetector) -> Finding {
        let severity = match detector.impact.to_lowercase().as_str() {
            "high" => Severity::High,
            "medium" => Severity::Medium,
            "low" => Severity::Low,
            "informational" => Severity::Informational,
            "optimization" => Severity::Gas,
            _ => Severity::Informational,
        };

        let confidence = match detector.confidence.to_lowercase().as_str() {
            "high" => 0.9,
            "medium" => 0.7,
            "low" => 0.5,
            _ => 0.5,
        };

        let (file, line) = detector
            .elements
            .first()
            .and_then(|e| e.source_mapping.as_ref())
            .map(|sm| {
                let file = sm
                    .filename_relative
                    .clone()
                    .unwrap_or_else(|| "unknown".to_string());
                let line = sm.lines.first().copied();
                (PathBuf::from(file), line)
            })
            .unwrap_or_else(|| (PathBuf::from("unknown"), None));

        let mut finding = Finding::new(
            &detector.check,
            &detector.description,
            severity,
            FindingSource::Slither {
                detector: detector.check.clone(),
            },
            file,
        )
        .with_confidence(confidence);

        if let Some(l) = line {
            finding = finding.at_line(l);
        }

        finding
    }
}

impl Default for Slither {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ToolRunner for Slither {
    fn name(&self) -> &str {
        "slither"
    }

    async fn is_available(&self) -> bool {
        command_exists(self.binary_path.to_str().unwrap_or("slither")).await
    }

    async fn run(&self, project_path: &Path) -> anyhow::Result<ToolOutput> {
        let (success, stdout, stderr) = run_command(
            self.binary_path.to_str().unwrap_or("slither"),
            &[".", "--json", "-"],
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
            self.binary_path.to_str().unwrap_or("slither"),
            &[file_path.to_str().unwrap_or("."), "--json", "-"],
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
