use async_trait::async_trait;
use std::path::Path;
use tokio::process::Command;
use reap_core::Finding;

/// Output from a tool run
#[derive(Debug)]
pub struct ToolOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    pub findings: Vec<Finding>,
}

/// Trait for security tool runners
#[async_trait]
pub trait ToolRunner: Send + Sync {
    /// Tool name
    fn name(&self) -> &str;
    
    /// Check if tool is available
    async fn is_available(&self) -> bool;
    
    /// Run the tool on a project
    async fn run(&self, project_path: &Path) -> anyhow::Result<ToolOutput>;
    
    /// Run the tool on a specific file
    async fn run_file(&self, file_path: &Path) -> anyhow::Result<ToolOutput>;
}

/// Helper to run a command and capture output
pub async fn run_command(program: &str, args: &[&str], cwd: &Path) -> anyhow::Result<(bool, String, String)> {
    let output = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .await?;
    
    Ok((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    ))
}

/// Check if a command exists
pub async fn command_exists(program: &str) -> bool {
    Command::new("which")
        .arg(program)
        .output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false)
}
