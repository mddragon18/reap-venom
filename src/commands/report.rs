use colored::Colorize;
use reap_core::{Config, Finding, Project, Severity};
use reap_store::{Issue, RunStore};
use std::io::Write;
use std::path::PathBuf;

pub async fn run(
    path: PathBuf,
    format: String,
    output: Option<PathBuf>,
    _config: Config,
) -> anyhow::Result<()> {
    let path = std::fs::canonicalize(&path)?;

    println!("{} {}", "Generating report for:".cyan(), path.display());

    let project = Project::detect(&path)?;
    let store = RunStore::new(&path);

    // Load the latest run's results
    let (findings, issues) = match store.latest_run_id()? {
        Some(run_id) => {
            println!("{} {}", "Using run:".cyan(), run_id);
            let findings = store.load_findings(run_id)?;
            let issues = store.load_issues(run_id)?;
            (findings, issues)
        }
        None => {
            println!(
                "{}",
                "No scan results found. Run `reap scan` first.".yellow()
            );
            return Ok(());
        }
    };

    let output_path = output.unwrap_or_else(|| {
        path.join(format!(
            "reap-report.{}",
            match format.as_str() {
                "json" => "json",
                "html" => "html",
                _ => "md",
            }
        ))
    });

    match format.as_str() {
        "markdown" | "md" => {
            generate_markdown(&project, &findings, &issues, &output_path)?;
        }
        "json" => {
            generate_json(&project, &findings, &issues, &output_path)?;
        }
        "html" => {
            println!("{}", "HTML reports coming soon!".yellow());
            return Ok(());
        }
        _ => {
            eprintln!("{}", "Unknown format. Use: markdown, json, html".red());
            return Ok(());
        }
    }

    println!("{} {}", "Report saved:".green(), output_path.display());

    Ok(())
}

pub fn generate_markdown(
    project: &Project,
    findings: &[Finding],
    issues: &[Issue],
    output: &PathBuf,
) -> anyhow::Result<()> {
    let mut file = std::fs::File::create(output)?;

    writeln!(file, "# Security Audit Report")?;
    writeln!(file)?;
    writeln!(file, "**Project:** {}", project.name)?;
    writeln!(file, "**Type:** {}", project.project_type)?;
    writeln!(
        file,
        "**Date:** {}",
        chrono::Local::now().format("%Y-%m-%d")
    )?;
    writeln!(file, "**Tool:** reap-venom v0.1.0")?;
    writeln!(file)?;

    // Summary
    writeln!(file, "## Summary")?;
    writeln!(file)?;
    writeln!(file, "| Metric | Count |")?;
    writeln!(file, "|--------|-------|")?;
    writeln!(file, "| Total Findings (raw) | {} |", findings.len())?;
    writeln!(file, "| Issues (triaged) | {} |", issues.len())?;

    let sev_counts: Vec<(&str, usize)> = vec![
        (
            "Critical",
            issues
                .iter()
                .filter(|i| i.severity == Severity::Critical)
                .count(),
        ),
        (
            "High",
            issues
                .iter()
                .filter(|i| i.severity == Severity::High)
                .count(),
        ),
        (
            "Medium",
            issues
                .iter()
                .filter(|i| i.severity == Severity::Medium)
                .count(),
        ),
        (
            "Low",
            issues
                .iter()
                .filter(|i| i.severity == Severity::Low)
                .count(),
        ),
        (
            "Informational",
            issues
                .iter()
                .filter(|i| i.severity == Severity::Informational)
                .count(),
        ),
        (
            "Gas",
            issues
                .iter()
                .filter(|i| i.severity == Severity::Gas)
                .count(),
        ),
    ];
    for (label, count) in &sev_counts {
        if *count > 0 {
            writeln!(file, "| {} | {} |", label, count)?;
        }
    }
    writeln!(file)?;

    // Issues section
    if !issues.is_empty() {
        writeln!(file, "## Issues")?;
        writeln!(file)?;

        let mut sorted = issues.to_vec();
        sorted.sort_by(|a, b| a.severity.cmp(&b.severity));

        for (i, issue) in sorted.iter().enumerate() {
            writeln!(
                file,
                "### {}. [{}] {} ({})",
                i + 1,
                issue.severity,
                issue.title,
                issue.status
            )?;
            writeln!(file)?;
            writeln!(file, "**Confidence:** {:.0}%", issue.confidence * 100.0)?;
            writeln!(file)?;

            if let Some(ref cwe) = issue.cwe {
                writeln!(file, "**CWE:** {}", cwe)?;
                writeln!(file)?;
            }

            if let Some(ref loc) = issue.primary_location {
                writeln!(file, "**Location:** `{}:{}`", loc.file.display(), loc.line)?;
                writeln!(file)?;
            }

            writeln!(file, "{}", issue.description)?;
            writeln!(file)?;

            if !issue.affected_files.is_empty() {
                writeln!(file, "**Affected files:**")?;
                for f in &issue.affected_files {
                    writeln!(file, "- `{}`", f.display())?;
                }
                writeln!(file)?;
            }

            if !issue.evidence.is_empty() {
                writeln!(file, "**Evidence:**")?;
                for ev in &issue.evidence {
                    let desc = ev.description.as_deref().unwrap_or("(no description)");
                    writeln!(
                        file,
                        "- [{}] {} (artifact: `{}`)",
                        ev.kind.as_str(),
                        desc,
                        ev.artifact_ref.path.display()
                    )?;
                }
                writeln!(file)?;
            }

            // Related findings cross-reference
            if !issue.related_findings.is_empty() {
                let related_details: Vec<String> = issue
                    .related_findings
                    .iter()
                    .filter_map(|fid| {
                        findings.iter().find(|f| f.id == *fid).map(|f| {
                            format!(
                                "`{}` ({}, {}:{})",
                                f.title.chars().take(40).collect::<String>(),
                                f.source,
                                f.file.display(),
                                f.line.map(|l| l.to_string()).unwrap_or_else(|| "?".into()),
                            )
                        })
                    })
                    .collect();

                if !related_details.is_empty() {
                    writeln!(file, "**Related findings:**")?;
                    for detail in &related_details {
                        writeln!(file, "- {}", detail)?;
                    }
                    writeln!(file)?;
                }
            }

            if !issue.recommendations.is_empty() {
                writeln!(file, "**Recommendations:**")?;
                for rec in &issue.recommendations {
                    writeln!(file, "- {}", rec)?;
                }
                writeln!(file)?;
            }

            writeln!(file, "---")?;
            writeln!(file)?;
        }
    }

    // Findings appendix
    if !findings.is_empty() {
        writeln!(file, "## Appendix: Raw Findings")?;
        writeln!(file)?;
        writeln!(file, "| # | Severity | Title | File | Source |")?;
        writeln!(file, "|---|----------|-------|------|--------|")?;

        for (i, f) in findings.iter().take(100).enumerate() {
            writeln!(
                file,
                "| {} | {} | {} | `{}:{}` | {} |",
                i + 1,
                f.severity,
                f.title.chars().take(60).collect::<String>(),
                f.file.display(),
                f.line
                    .map(|l| l.to_string())
                    .unwrap_or_else(|| "?".to_string()),
                f.source,
            )?;
        }
        if findings.len() > 100 {
            writeln!(file, "\n*...and {} more findings*", findings.len() - 100)?;
        }
    }

    writeln!(file)?;
    writeln!(file, "---")?;
    writeln!(file, "*Generated by reap-venom*")?;

    Ok(())
}

pub fn generate_json(
    project: &Project,
    findings: &[Finding],
    issues: &[Issue],
    output: &PathBuf,
) -> anyhow::Result<()> {
    let report = serde_json::json!({
        "schema_version": "1.0.0",
        "project": project.name,
        "project_type": project.project_type.to_string(),
        "date": chrono::Local::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        "summary": {
            "total_findings": findings.len(),
            "total_issues": issues.len(),
        },
        "issues": issues.iter().map(|issue| {
            serde_json::json!({
                "issue_id": issue.issue_id.to_string(),
                "title": issue.title,
                "description": issue.description,
                "severity": issue.severity.to_string(),
                "confidence": issue.confidence,
                "status": issue.status.as_str(),
                "affected_files": issue.affected_files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
                "recommendations": issue.recommendations,
                "cwe": issue.cwe,
            })
        }).collect::<Vec<_>>(),
    });

    let content = serde_json::to_string_pretty(&report)?;
    std::fs::write(output, &content)?;

    Ok(())
}
