//! RunStore - manages `.reap/runs/<run_id>/` artifact directories
//!
//! Directory layout:
//!
//! ```text
//! .reap/
//!   runs/
//!     <run_id>/
//!       run.json          # AuditRun manifest
//!       findings.json     # Raw findings from tools
//!       issues.json       # Triaged issues
//!       stages/
//!         detect_project/
//!           project.json
//!         run_static_tools/
//!           slither/
//!             stdout.txt
//!             stderr.txt
//!             output.json
//!           aderyn/
//!             stdout.txt
//!             output.json
//!         normalize_dedup/
//!           normalized.json
//!         llm_triage/
//!           triage_request.json
//!           triage_response.json
//!         generate_report/
//!           report.md
//!           report.json
//! ```

use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use crate::{AuditRun, Issue};
use reap_core::Finding;

/// Manages the `.reap/` artifact directory for a project
pub struct RunStore {
    /// Project root directory
    project_root: PathBuf,

    /// Path to .reap directory
    reap_dir: PathBuf,

    /// Current run ID (if active)
    current_run_id: Option<Uuid>,
}

impl RunStore {
    /// Create a new RunStore for a project
    pub fn new(project_root: impl AsRef<Path>) -> Self {
        let project_root = project_root.as_ref().to_path_buf();
        let reap_dir = project_root.join(".reap");

        Self {
            project_root,
            reap_dir,
            current_run_id: None,
        }
    }

    /// Initialize the .reap directory structure
    pub fn init(&self) -> Result<()> {
        fs::create_dir_all(self.runs_dir())?;

        // Create .gitignore to exclude large artifacts
        let gitignore = self.reap_dir.join(".gitignore");
        if !gitignore.exists() {
            fs::write(
                &gitignore,
                "# Ignore large artifacts\nruns/*/stages/*/stdout.txt\nruns/*/stages/*/stderr.txt\n",
            )?;
        }

        Ok(())
    }

    /// Get the runs directory
    pub fn runs_dir(&self) -> PathBuf {
        self.reap_dir.join("runs")
    }

    /// Get a specific run's directory
    pub fn run_dir(&self, run_id: Uuid) -> PathBuf {
        self.runs_dir().join(run_id.to_string())
    }

    /// Start a new audit run
    pub fn start_run(&mut self) -> Result<AuditRun> {
        self.init()?;

        let run = AuditRun::new(self.project_root.clone());
        self.current_run_id = Some(run.run_id);

        // Create run directory
        let run_dir = self.run_dir(run.run_id);
        fs::create_dir_all(&run_dir)?;
        fs::create_dir_all(run_dir.join("stages"))?;

        // Save initial manifest
        self.save_run(&run)?;

        tracing::info!(run_id = %run.run_id, "Started new audit run");

        Ok(run)
    }

    /// Resume an existing run
    pub fn resume_run(&mut self, run_id: Uuid) -> Result<AuditRun> {
        let run = self.load_run(run_id)?;
        self.current_run_id = Some(run_id);

        tracing::info!(run_id = %run_id, "Resumed audit run");

        Ok(run)
    }

    /// Load a run by ID
    pub fn load_run(&self, run_id: Uuid) -> Result<AuditRun> {
        let run_file = self.run_dir(run_id).join("run.json");
        let content = fs::read_to_string(&run_file)
            .with_context(|| format!("Failed to read run file: {}", run_file.display()))?;
        let run: AuditRun =
            serde_json::from_str(&content).with_context(|| "Failed to parse run.json")?;
        Ok(run)
    }

    /// Save a run manifest
    pub fn save_run(&self, run: &AuditRun) -> Result<()> {
        let run_file = self.run_dir(run.run_id).join("run.json");
        let content = serde_json::to_string_pretty(run)?;
        fs::write(&run_file, content)?;
        Ok(())
    }

    /// Get the current run directory
    pub fn current_run_dir(&self) -> Option<PathBuf> {
        self.current_run_id.map(|id| self.run_dir(id))
    }

    /// Get/create a stage directory
    pub fn stage_dir(&self, run_id: Uuid, stage_name: &str) -> Result<PathBuf> {
        let dir = self.run_dir(run_id).join("stages").join(stage_name);
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Get/create a tool output directory within a stage
    pub fn tool_dir(&self, run_id: Uuid, stage_name: &str, tool_name: &str) -> Result<PathBuf> {
        let dir = self.stage_dir(run_id, stage_name)?.join(tool_name);
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Save raw findings from tools
    pub fn save_findings(&self, run_id: Uuid, findings: &[Finding]) -> Result<PathBuf> {
        let file = self.run_dir(run_id).join("findings.json");
        let content = serde_json::to_string_pretty(findings)?;
        fs::write(&file, content)?;
        Ok(file)
    }

    /// Load findings
    pub fn load_findings(&self, run_id: Uuid) -> Result<Vec<Finding>> {
        let file = self.run_dir(run_id).join("findings.json");
        if !file.exists() {
            return Ok(Vec::new());
        }
        let content = fs::read_to_string(&file)?;
        let findings: Vec<Finding> = serde_json::from_str(&content)?;
        Ok(findings)
    }

    /// Save triaged issues
    pub fn save_issues(&self, run_id: Uuid, issues: &[Issue]) -> Result<PathBuf> {
        let file = self.run_dir(run_id).join("issues.json");
        let content = serde_json::to_string_pretty(issues)?;
        fs::write(&file, content)?;
        Ok(file)
    }

    /// Load issues
    pub fn load_issues(&self, run_id: Uuid) -> Result<Vec<Issue>> {
        let file = self.run_dir(run_id).join("issues.json");
        if !file.exists() {
            return Ok(Vec::new());
        }
        let content = fs::read_to_string(&file)?;
        let issues: Vec<Issue> = serde_json::from_str(&content)?;
        Ok(issues)
    }

    /// Save an arbitrary artifact
    pub fn save_artifact(
        &self,
        run_id: Uuid,
        relative_path: &str,
        content: &str,
    ) -> Result<PathBuf> {
        let file = self.run_dir(run_id).join(relative_path);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&file, content)?;
        Ok(file)
    }

    /// Save binary artifact
    pub fn save_artifact_bytes(
        &self,
        run_id: Uuid,
        relative_path: &str,
        content: &[u8],
    ) -> Result<PathBuf> {
        let file = self.run_dir(run_id).join(relative_path);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&file, content)?;
        Ok(file)
    }

    /// Load an artifact
    pub fn load_artifact(&self, run_id: Uuid, relative_path: &str) -> Result<String> {
        let file = self.run_dir(run_id).join(relative_path);
        let content = fs::read_to_string(&file)?;
        Ok(content)
    }

    /// List all runs
    pub fn list_runs(&self) -> Result<Vec<Uuid>> {
        let runs_dir = self.runs_dir();
        if !runs_dir.exists() {
            return Ok(Vec::new());
        }

        let mut runs = Vec::new();
        for entry in fs::read_dir(runs_dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                && let Some(name) = entry.file_name().to_str()
                && let Ok(id) = Uuid::parse_str(name)
            {
                runs.push(id);
            }
        }

        Ok(runs)
    }

    /// Get the latest run
    pub fn latest_run(&self) -> Result<Option<AuditRun>> {
        let runs = self.list_runs()?;

        let mut latest: Option<AuditRun> = None;
        for run_id in runs {
            if let Ok(run) = self.load_run(run_id) {
                match &latest {
                    None => latest = Some(run),
                    Some(l) if run.created_at > l.created_at => latest = Some(run),
                    _ => {}
                }
            }
        }

        Ok(latest)
    }

    /// Get the latest run ID (convenience)
    pub fn latest_run_id(&self) -> Result<Option<Uuid>> {
        Ok(self.latest_run()?.map(|r| r.run_id))
    }

    /// Delete a run and all its artifacts
    pub fn delete_run(&self, run_id: Uuid) -> Result<()> {
        let dir = self.run_dir(run_id);
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        Ok(())
    }

    /// Get path relative to run directory
    pub fn relative_path(&self, run_id: Uuid, absolute_path: &Path) -> Option<PathBuf> {
        let run_dir = self.run_dir(run_id);
        absolute_path
            .strip_prefix(&run_dir)
            .ok()
            .map(|p| p.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_run_store_lifecycle() {
        let temp = tempdir().unwrap();
        let mut store = RunStore::new(temp.path());

        // Start a run
        let run = store.start_run().unwrap();
        assert!(store.run_dir(run.run_id).exists());

        // Save and load
        store.save_run(&run).unwrap();
        let loaded = store.load_run(run.run_id).unwrap();
        assert_eq!(loaded.run_id, run.run_id);

        // List runs
        let runs = store.list_runs().unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0], run.run_id);

        // Delete
        store.delete_run(run.run_id).unwrap();
        assert!(!store.run_dir(run.run_id).exists());
    }
}
