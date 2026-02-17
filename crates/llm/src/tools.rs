//! Typed repository tools for LLM agents
//!
//! These tools provide safe, guarded access to repository files with:
//! - Path validation (no absolute paths, no `..`, enforced root prefix)
//! - Resource limits (max lines, max bytes, max results)
//! - Structured input/output with serde

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Maximum bytes to read in a single read_slice call
const MAX_READ_BYTES: usize = 64 * 1024; // 64KB
/// Maximum lines to read in a single read_slice call  
const MAX_READ_LINES: usize = 500;
/// Maximum results from grep
const MAX_GREP_RESULTS: usize = 100;
/// Maximum files from list_files
const MAX_LIST_FILES: usize = 500;

/// Error type for tool operations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolError {
    pub code: String,
    pub message: String,
}

impl ToolError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn path_violation(msg: impl Into<String>) -> Self {
        Self::new("PATH_VIOLATION", msg)
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new("NOT_FOUND", msg)
    }

    pub fn io_error(msg: impl Into<String>) -> Self {
        Self::new("IO_ERROR", msg)
    }

    pub fn invalid_args(msg: impl Into<String>) -> Self {
        Self::new("INVALID_ARGS", msg)
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for ToolError {}

/// Result type for tool operations
pub type ToolResult<T> = Result<T, ToolError>;

// ============================================================================
// Tool Definitions (for JSON Schema generation)
// ============================================================================

/// Definition of a tool that can be called by the LLM
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value, // JSON Schema for parameters
}

/// All available repo tools
pub fn repo_tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "list_files".to_string(),
            description: "List files matching a glob pattern in the repository".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "glob": {
                        "type": "string",
                        "description": "Glob pattern to match files (e.g., '*.sol', 'contracts/**/*.sol')"
                    },
                    "max_results": {
                        "type": "integer",
                        "description": "Maximum number of results to return (default: 100, max: 500)"
                    }
                },
                "required": ["glob"]
            }),
        },
        ToolDefinition {
            name: "read_slice".to_string(),
            description: "Read a slice of a file with optional line range. Returns file contents with line numbers.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Relative path to the file (e.g., 'contracts/Token.sol')"
                    },
                    "start_line": {
                        "type": "integer",
                        "description": "Starting line number (1-indexed, default: 1)"
                    },
                    "end_line": {
                        "type": "integer",
                        "description": "Ending line number (inclusive, default: start_line + 500)"
                    },
                    "max_bytes": {
                        "type": "integer",
                        "description": "Maximum bytes to return (default: 65536)"
                    }
                },
                "required": ["path"]
            }),
        },
        ToolDefinition {
            name: "grep".to_string(),
            description: "Search for a pattern in files. Returns matching lines with file paths and line numbers.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "pattern": {
                        "type": "string",
                        "description": "Search pattern (case-insensitive substring match)"
                    },
                    "include_globs": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "File patterns to include (e.g., ['*.sol']). Defaults to all files."
                    },
                    "max_results": {
                        "type": "integer",
                        "description": "Maximum number of matching lines to return (default: 50, max: 100)"
                    }
                },
                "required": ["pattern"]
            }),
        },
    ]
}

// ============================================================================
// Tool Input/Output Types
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListFilesInput {
    pub glob: String,
    #[serde(default = "default_list_max")]
    pub max_results: usize,
}

fn default_list_max() -> usize {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListFilesOutput {
    pub files: Vec<String>,
    pub total_found: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadSliceInput {
    pub path: String,
    #[serde(default = "default_start_line")]
    pub start_line: usize,
    pub end_line: Option<usize>,
    #[serde(default = "default_max_bytes")]
    pub max_bytes: usize,
}

fn default_start_line() -> usize {
    1
}
fn default_max_bytes() -> usize {
    MAX_READ_BYTES
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadSliceOutput {
    pub path: String,
    pub start_line: usize,
    pub end_line: usize,
    pub total_lines: usize,
    pub content: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrepInput {
    pub pattern: String,
    #[serde(default)]
    pub include_globs: Vec<String>,
    #[serde(default = "default_grep_max")]
    pub max_results: usize,
}

fn default_grep_max() -> usize {
    50
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrepMatch {
    pub file: String,
    pub line: usize,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrepOutput {
    pub matches: Vec<GrepMatch>,
    pub total_matches: usize,
    pub truncated: bool,
}

// ============================================================================
// Tool Call Request/Response (for LLM interaction)
// ============================================================================

/// A tool call from the LLM
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

/// Result of executing a tool call
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallResult {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ToolError>,
}

impl ToolCallResult {
    pub fn success(id: String, name: String, result: serde_json::Value) -> Self {
        Self {
            id,
            name,
            result: Some(result),
            error: None,
        }
    }

    pub fn failure(id: String, name: String, error: ToolError) -> Self {
        Self {
            id,
            name,
            result: None,
            error: Some(error),
        }
    }
}

// ============================================================================
// RepoTools - The main tool executor
// ============================================================================

/// Executor for repository tools with path safety guarantees
pub struct RepoTools {
    project_root: PathBuf,
}

impl RepoTools {
    /// Create a new RepoTools executor with the given project root
    pub fn new(project_root: impl Into<PathBuf>) -> Self {
        Self {
            project_root: project_root.into(),
        }
    }

    /// Get the project root path
    pub fn project_root(&self) -> &Path {
        &self.project_root
    }

    /// Validate and resolve a path, ensuring it's within project bounds
    fn safe_path(&self, path: &str) -> ToolResult<PathBuf> {
        // Reject absolute paths
        if path.starts_with('/') || path.starts_with('\\') {
            return Err(ToolError::path_violation("Absolute paths are not allowed"));
        }

        // Reject path traversal using component-level checking (avoids false positives
        // on filenames like "foo..bar")
        let p = Path::new(path);
        for component in p.components() {
            if matches!(component, std::path::Component::ParentDir) {
                return Err(ToolError::path_violation(
                    "Path traversal (..) is not allowed",
                ));
            }
        }

        // Clean the path
        let clean_path = path.trim_start_matches("./");

        // Resolve to absolute path
        let full_path = self.project_root.join(clean_path);

        // Canonicalize the project root once
        let root_canonical = self
            .project_root
            .canonicalize()
            .map_err(|e| ToolError::io_error(format!("Cannot resolve project root: {}", e)))?;

        if full_path.exists() {
            // For existing paths, canonicalize to resolve symlinks and verify
            let resolved = full_path
                .canonicalize()
                .map_err(|e| ToolError::io_error(e.to_string()))?;

            if !resolved.starts_with(&root_canonical) {
                return Err(ToolError::path_violation("Path escapes project root"));
            }
            Ok(resolved)
        } else {
            // For non-existent paths, walk up to the nearest existing ancestor and
            // canonicalize that, then append the remaining components.
            let mut existing_prefix = full_path.clone();
            let mut tail_components: Vec<std::ffi::OsString> = Vec::new();

            while !existing_prefix.exists() {
                if let Some(file_name) = existing_prefix.file_name() {
                    tail_components.push(file_name.to_os_string());
                    existing_prefix = existing_prefix
                        .parent()
                        .unwrap_or(&self.project_root)
                        .to_path_buf();
                } else {
                    break;
                }
            }

            let resolved_prefix = existing_prefix
                .canonicalize()
                .map_err(|e| ToolError::io_error(e.to_string()))?;

            if !resolved_prefix.starts_with(&root_canonical) {
                return Err(ToolError::path_violation("Path escapes project root"));
            }

            // Reconstruct the full path with canonicalized prefix
            let mut resolved = resolved_prefix;
            for part in tail_components.into_iter().rev() {
                resolved = resolved.join(part);
            }
            Ok(resolved)
        }
    }

    /// Execute a tool call and return the result
    pub fn execute(&self, call: &ToolCall) -> ToolCallResult {
        match call.name.as_str() {
            "list_files" => self.execute_list_files(call),
            "read_slice" => self.execute_read_slice(call),
            "grep" => self.execute_grep(call),
            _ => ToolCallResult::failure(
                call.id.clone(),
                call.name.clone(),
                ToolError::invalid_args(format!("Unknown tool: {}", call.name)),
            ),
        }
    }

    /// Execute multiple tool calls
    pub fn execute_all(&self, calls: &[ToolCall]) -> Vec<ToolCallResult> {
        calls.iter().map(|c| self.execute(c)).collect()
    }

    // --- Tool implementations ---

    fn execute_list_files(&self, call: &ToolCall) -> ToolCallResult {
        let input: ListFilesInput = match serde_json::from_value(call.arguments.clone()) {
            Ok(i) => i,
            Err(e) => {
                return ToolCallResult::failure(
                    call.id.clone(),
                    call.name.clone(),
                    ToolError::invalid_args(format!("Invalid arguments: {}", e)),
                );
            }
        };

        match self.list_files(input) {
            Ok(output) => ToolCallResult::success(
                call.id.clone(),
                call.name.clone(),
                serde_json::to_value(output).unwrap(),
            ),
            Err(e) => ToolCallResult::failure(call.id.clone(), call.name.clone(), e),
        }
    }

    fn execute_read_slice(&self, call: &ToolCall) -> ToolCallResult {
        let input: ReadSliceInput = match serde_json::from_value(call.arguments.clone()) {
            Ok(i) => i,
            Err(e) => {
                return ToolCallResult::failure(
                    call.id.clone(),
                    call.name.clone(),
                    ToolError::invalid_args(format!("Invalid arguments: {}", e)),
                );
            }
        };

        match self.read_slice(input) {
            Ok(output) => ToolCallResult::success(
                call.id.clone(),
                call.name.clone(),
                serde_json::to_value(output).unwrap(),
            ),
            Err(e) => ToolCallResult::failure(call.id.clone(), call.name.clone(), e),
        }
    }

    fn execute_grep(&self, call: &ToolCall) -> ToolCallResult {
        let input: GrepInput = match serde_json::from_value(call.arguments.clone()) {
            Ok(i) => i,
            Err(e) => {
                return ToolCallResult::failure(
                    call.id.clone(),
                    call.name.clone(),
                    ToolError::invalid_args(format!("Invalid arguments: {}", e)),
                );
            }
        };

        match self.grep(input) {
            Ok(output) => ToolCallResult::success(
                call.id.clone(),
                call.name.clone(),
                serde_json::to_value(output).unwrap(),
            ),
            Err(e) => ToolCallResult::failure(call.id.clone(), call.name.clone(), e),
        }
    }

    /// List files matching a glob pattern
    pub fn list_files(&self, input: ListFilesInput) -> ToolResult<ListFilesOutput> {
        let max_results = input.max_results.min(MAX_LIST_FILES);
        let pattern = &input.glob;

        // Use glob pattern matching
        let matcher = glob::Pattern::new(pattern)
            .map_err(|e| ToolError::invalid_args(format!("Invalid glob pattern: {}", e)))?;

        let mut files = Vec::new();
        let mut total_found = 0usize;

        for entry in WalkDir::new(&self.project_root)
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if entry.file_type().is_file() {
                // Get path relative to project root
                if let Ok(rel_path) = entry.path().strip_prefix(&self.project_root) {
                    let rel_str = rel_path.to_string_lossy();

                    // Match against pattern
                    if matcher.matches(&rel_str)
                        || matcher.matches(entry.file_name().to_string_lossy().as_ref())
                    {
                        total_found += 1;
                        if files.len() < max_results {
                            files.push(rel_str.to_string());
                        }
                    }
                }
            }
        }

        Ok(ListFilesOutput {
            truncated: total_found > files.len(),
            total_found,
            files,
        })
    }

    /// Read a slice of a file
    pub fn read_slice(&self, input: ReadSliceInput) -> ToolResult<ReadSliceOutput> {
        let full_path = self.safe_path(&input.path)?;

        if !full_path.exists() {
            return Err(ToolError::not_found(format!(
                "File not found: {}",
                input.path
            )));
        }

        if !full_path.is_file() {
            return Err(ToolError::invalid_args(format!(
                "Not a file: {}",
                input.path
            )));
        }

        let file = fs::File::open(&full_path).map_err(|e| ToolError::io_error(e.to_string()))?;
        let reader = BufReader::new(file);

        let start_line = input.start_line.max(1);
        let max_lines = MAX_READ_LINES;
        let end_line = input.end_line.unwrap_or(start_line + max_lines - 1);
        let max_bytes = input.max_bytes.min(MAX_READ_BYTES);

        let mut content = String::new();
        let mut current_line = 0usize;
        let mut actual_end_line = start_line;
        let mut total_lines = 0usize;
        let mut truncated = false;
        let mut stopped_reading = false;

        for line_result in reader.lines() {
            current_line += 1;
            total_lines = current_line;

            if stopped_reading {
                // Just counting remaining lines
                continue;
            }

            if current_line < start_line {
                continue;
            }

            if current_line > end_line {
                stopped_reading = true;
                continue;
            }

            let line = line_result.map_err(|e| ToolError::io_error(e.to_string()))?;

            // Check if adding this line would exceed max bytes
            let line_with_num = format!("{:>5} | {}\n", current_line, line);
            if content.len() + line_with_num.len() > max_bytes {
                truncated = true;
                stopped_reading = true;
                continue;
            }

            content.push_str(&line_with_num);
            actual_end_line = current_line;
        }

        Ok(ReadSliceOutput {
            path: input.path,
            start_line,
            end_line: actual_end_line,
            total_lines,
            content,
            truncated,
        })
    }

    /// Search for pattern in files
    pub fn grep(&self, input: GrepInput) -> ToolResult<GrepOutput> {
        let max_results = input.max_results.min(MAX_GREP_RESULTS);
        let pattern_lower = input.pattern.to_lowercase();

        // Build glob matchers for include patterns
        let matchers: Vec<glob::Pattern> = if input.include_globs.is_empty() {
            vec![] // Empty means match all
        } else {
            input
                .include_globs
                .iter()
                .filter_map(|p| glob::Pattern::new(p).ok())
                .collect()
        };

        let mut matches = Vec::new();
        let mut total_matches = 0usize;

        for entry in WalkDir::new(&self.project_root)
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }

            // Get path relative to project root
            let rel_path = match entry.path().strip_prefix(&self.project_root) {
                Ok(p) => p.to_string_lossy().to_string(),
                Err(_) => continue,
            };

            // Check if file matches include patterns
            if !matchers.is_empty() {
                let file_name = entry.file_name().to_string_lossy();
                let matches_pattern = matchers
                    .iter()
                    .any(|m| m.matches(&rel_path) || m.matches(file_name.as_ref()));
                if !matches_pattern {
                    continue;
                }
            }

            // Skip binary files and very large files
            let metadata = match entry.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            if metadata.len() > 1024 * 1024 {
                continue; // Skip files > 1MB
            }

            // Read and search file
            let content = match fs::read_to_string(entry.path()) {
                Ok(c) => c,
                Err(_) => continue, // Skip unreadable files (binary, permissions, etc.)
            };

            for (line_num, line) in content.lines().enumerate() {
                if line.to_lowercase().contains(&pattern_lower) {
                    total_matches += 1;
                    if matches.len() < max_results {
                        matches.push(GrepMatch {
                            file: rel_path.clone(),
                            line: line_num + 1,                        // 1-indexed
                            content: line.chars().take(200).collect(), // Truncate long lines
                        });
                    }
                }
            }
        }

        Ok(GrepOutput {
            truncated: total_matches > matches.len(),
            total_matches,
            matches,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::write;
    use tempfile::tempdir;

    #[test]
    fn test_path_validation() {
        let dir = tempdir().unwrap();
        let tools = RepoTools::new(dir.path());

        // Reject absolute paths
        assert!(tools.safe_path("/etc/passwd").is_err());

        // Reject path traversal
        assert!(tools.safe_path("../secret").is_err());
        assert!(tools.safe_path("foo/../../../etc/passwd").is_err());

        // Accept valid relative paths
        assert!(tools.safe_path("contracts/Token.sol").is_ok());
        assert!(tools.safe_path("./src/lib.rs").is_ok());

        // Accept filenames containing ".." as a substring (not a component)
        assert!(tools.safe_path("foo..bar.txt").is_ok());
    }

    #[test]
    fn test_list_files() {
        let dir = tempdir().unwrap();
        let contracts = dir.path().join("contracts");
        fs::create_dir(&contracts).unwrap();
        write(contracts.join("Token.sol"), "contract Token {}").unwrap();
        write(contracts.join("Vault.sol"), "contract Vault {}").unwrap();
        write(dir.path().join("README.md"), "# Readme").unwrap();

        let tools = RepoTools::new(dir.path());

        let result = tools
            .list_files(ListFilesInput {
                glob: "*.sol".to_string(),
                max_results: 100,
            })
            .unwrap();

        assert_eq!(result.files.len(), 2);
        assert!(!result.truncated);
    }

    #[test]
    fn test_read_slice() {
        let dir = tempdir().unwrap();
        let content = (1..=100)
            .map(|i| format!("line {}", i))
            .collect::<Vec<_>>()
            .join("\n");
        write(dir.path().join("test.txt"), &content).unwrap();

        let tools = RepoTools::new(dir.path());

        let result = tools
            .read_slice(ReadSliceInput {
                path: "test.txt".to_string(),
                start_line: 10,
                end_line: Some(20),
                max_bytes: MAX_READ_BYTES,
            })
            .unwrap();

        assert_eq!(result.start_line, 10);
        assert_eq!(result.end_line, 20);
        assert!(result.content.contains("line 10"));
        assert!(result.content.contains("line 20"));
        assert!(!result.content.contains("line 21"));
    }

    #[test]
    fn test_grep() {
        let dir = tempdir().unwrap();
        let contracts = dir.path().join("contracts");
        fs::create_dir(&contracts).unwrap();
        write(
            contracts.join("Token.sol"),
            "contract Token {\n  function transfer() {}\n  function approve() {}\n}",
        )
        .unwrap();
        write(
            contracts.join("Vault.sol"),
            "contract Vault {\n  function deposit() {}\n}",
        )
        .unwrap();

        let tools = RepoTools::new(dir.path());

        let result = tools
            .grep(GrepInput {
                pattern: "function".to_string(),
                include_globs: vec!["*.sol".to_string()],
                max_results: 50,
            })
            .unwrap();

        assert_eq!(result.total_matches, 3);
        assert!(!result.truncated);
    }
}
