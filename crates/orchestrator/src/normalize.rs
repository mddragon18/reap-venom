//! Finding normalization and deduplication

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use reap_core::{Finding, Severity};

/// Cluster of related findings (for deduplication)
#[derive(Debug, Clone)]
pub struct FindingCluster {
    /// Representative finding
    pub representative: Finding,

    /// All findings in this cluster
    pub members: Vec<Finding>,

    /// Cluster key used for grouping
    pub key: String,
}

/// Normalize findings to use project-relative paths
pub fn normalize_findings(findings: &[Finding], project_root: &Path) -> Vec<Finding> {
    findings
        .iter()
        .map(|f| {
            let mut normalized = f.clone();

            // Normalize file path to be relative to project root
            if normalized.file.is_absolute()
                && let Ok(rel) = normalized.file.strip_prefix(project_root)
            {
                normalized.file = rel.to_path_buf();
            }

            // Remove leading ./ if present
            let path_str = normalized.file.to_string_lossy();
            if let Some(stripped) = path_str.strip_prefix("./") {
                normalized.file = PathBuf::from(stripped);
            }

            normalized
        })
        .collect()
}

/// Deduplicate findings by (file, line, title, source_type)
///
/// Keeps the finding with highest confidence when duplicates are found
pub fn dedupe_findings(findings: Vec<Finding>) -> Vec<Finding> {
    let mut clusters: HashMap<String, Vec<Finding>> = HashMap::new();

    for finding in findings {
        let key = make_dedupe_key(&finding);
        clusters.entry(key).or_default().push(finding);
    }

    // Select representative from each cluster
    clusters
        .into_values()
        .map(|mut members| {
            // Sort by confidence descending
            members.sort_by(|a, b| {
                b.confidence
                    .partial_cmp(&a.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            // Take the highest confidence one
            let mut representative = members.remove(0);

            // Boost confidence if multiple tools found the same issue
            if !members.is_empty() {
                let sources: std::collections::HashSet<_> =
                    members.iter().map(|f| source_type(&f.source)).collect();

                // +0.1 for each additional independent source
                let boost = 0.1 * sources.len() as f32;
                representative.confidence = (representative.confidence + boost).min(1.0);
            }

            representative
        })
        .collect()
}

/// Create a deduplication key for a finding
fn make_dedupe_key(finding: &Finding) -> String {
    let file = finding.file.to_string_lossy();
    let line = finding.line.unwrap_or(0);
    let title = normalize_title(&finding.title);

    format!("{}:{}:{}", file, line, title)
}

/// Normalize a title for comparison (lowercase, remove common prefixes)
fn normalize_title(title: &str) -> String {
    let title = title.to_lowercase();

    // Remove common detector prefixes
    let prefixes = ["slither:", "aderyn:", "mythril:", "reap:"];
    let mut result = title.as_str();
    for prefix in prefixes {
        if let Some(stripped) = result.strip_prefix(prefix) {
            result = stripped.trim();
            break;
        }
    }

    // Normalize whitespace
    result.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Get the source type string for grouping
fn source_type(source: &reap_core::FindingSource) -> &'static str {
    match source {
        reap_core::FindingSource::Slither { .. } => "slither",
        reap_core::FindingSource::Aderyn { .. } => "aderyn",
        reap_core::FindingSource::Mythril { .. } => "mythril",
        reap_core::FindingSource::ReapVenom { .. } => "reap",
        reap_core::FindingSource::AI { .. } => "ai",
        reap_core::FindingSource::Manual => "manual",
    }
}

/// Group findings by severity
#[allow(dead_code)]
pub fn group_by_severity(findings: &[Finding]) -> HashMap<Severity, Vec<&Finding>> {
    let mut groups: HashMap<Severity, Vec<&Finding>> = HashMap::new();

    for finding in findings {
        groups.entry(finding.severity).or_default().push(finding);
    }

    groups
}

/// Group findings by file
#[allow(dead_code)]
pub fn group_by_file(findings: &[Finding]) -> HashMap<PathBuf, Vec<&Finding>> {
    let mut groups: HashMap<PathBuf, Vec<&Finding>> = HashMap::new();

    for finding in findings {
        groups
            .entry(finding.file.clone())
            .or_default()
            .push(finding);
    }

    groups
}

/// Sort findings by severity (Critical first) then by file
#[allow(dead_code)]
pub fn sort_by_priority(mut findings: Vec<Finding>) -> Vec<Finding> {
    findings.sort_by(|a, b| {
        // Severity (Critical < High < Medium < Low < Info < Gas for Ord)
        match a.severity.cmp(&b.severity) {
            std::cmp::Ordering::Equal => {
                // Then by file
                a.file.cmp(&b.file).then_with(|| {
                    // Then by line
                    a.line.cmp(&b.line)
                })
            }
            other => other,
        }
    });

    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use reap_core::FindingSource;
    use std::path::PathBuf;

    fn make_finding(title: &str, file: &str, line: usize, source: FindingSource) -> Finding {
        Finding::new(
            title,
            "test desc",
            Severity::Medium,
            source,
            PathBuf::from(file),
        )
        .at_line(line)
    }

    #[test]
    fn test_dedupe_same_finding() {
        let findings = vec![
            make_finding(
                "reentrancy",
                "Token.sol",
                10,
                FindingSource::Slither {
                    detector: "reentrancy".into(),
                },
            ),
            make_finding(
                "reentrancy",
                "Token.sol",
                10,
                FindingSource::Aderyn {
                    rule: "reentrancy".into(),
                },
            ),
        ];

        let deduped = dedupe_findings(findings);
        assert_eq!(deduped.len(), 1);
        // Confidence should be boosted
        assert!(deduped[0].confidence > 0.5);
    }

    #[test]
    fn test_dedupe_different_lines() {
        let findings = vec![
            make_finding(
                "reentrancy",
                "Token.sol",
                10,
                FindingSource::Slither {
                    detector: "reentrancy".into(),
                },
            ),
            make_finding(
                "reentrancy",
                "Token.sol",
                20,
                FindingSource::Slither {
                    detector: "reentrancy".into(),
                },
            ),
        ];

        let deduped = dedupe_findings(findings);
        assert_eq!(deduped.len(), 2); // Different lines = different issues
    }

    #[test]
    fn test_normalize_paths() {
        let project_root = PathBuf::from("/home/user/project");
        let findings = vec![
            make_finding(
                "test",
                "/home/user/project/contracts/Token.sol",
                1,
                FindingSource::Slither {
                    detector: "test".into(),
                },
            ),
            make_finding(
                "test2",
                "./contracts/Vault.sol",
                1,
                FindingSource::Slither {
                    detector: "test".into(),
                },
            ),
        ];

        let normalized = normalize_findings(&findings, &project_root);

        assert_eq!(normalized[0].file, PathBuf::from("contracts/Token.sol"));
        assert_eq!(normalized[1].file, PathBuf::from("contracts/Vault.sol"));
    }
}
