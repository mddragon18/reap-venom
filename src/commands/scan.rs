use colored::Colorize;
use std::path::PathBuf;
use uuid::Uuid;

use reap_core::{Config, Severity};
use reap_orchestrator::{Pipeline, PipelineBuilder};
use reap_store::RunStore;

#[allow(clippy::too_many_arguments)]
pub async fn run(
    path: PathBuf,
    _tools: Option<Vec<String>>,
    no_ai: bool,
    report: bool,
    mode: String,
    resume: Option<String>,
    force: bool,
    top: usize,
    format: String,
    config: Config,
) -> anyhow::Result<()> {
    let path = std::fs::canonicalize(&path)?;

    // JSON mode: suppress interactive output
    let quiet = format == "json";

    if !quiet {
        println!("{} {}", "Scanning:".cyan().bold(), path.display());
    }

    // Determine pipeline mode
    let mut pipeline = match mode.as_str() {
        "fast" => Pipeline::fast(),
        "standard" => {
            if no_ai {
                if !quiet {
                    println!("{}", "Note: --no-ai specified, using fast mode".yellow());
                }
                Pipeline::fast()
            } else {
                Pipeline::standard()
            }
        }
        "deep" => {
            if no_ai {
                if !quiet {
                    println!(
                        "{}",
                        "Note: --no-ai specified, skipping LLM stages (triage/verify)".yellow()
                    );
                }
                Pipeline::fast()
            } else {
                Pipeline::deep(top)
            }
        }
        _ => {
            if !quiet {
                println!(
                    "{}",
                    format!("Unknown mode '{}', using fast", mode).yellow()
                );
            }
            Pipeline::fast()
        }
    };

    if force {
        pipeline = pipeline.force_rerun();
    }

    // Parse resume run ID if provided
    let resume_run_id = resume.as_ref().and_then(|s| {
        Uuid::parse_str(s).ok().or_else(|| {
            if !quiet {
                println!(
                    "{}",
                    format!("Invalid run ID '{}', starting new run", s).yellow()
                );
            }
            None
        })
    });

    // Create executor with default stages
    let mut executor = PipelineBuilder::default_executor();

    // Provide LLM provider for LLM-based stages (triage, verification)
    if !no_ai && config.has_llm_key() {
        match reap_llm::create_provider(&config) {
            Ok(provider) => {
                executor.set_llm_provider(provider);
            }
            Err(e) => {
                if !quiet {
                    println!(
                        "{}",
                        format!("Warning: Could not create LLM provider: {}", e).yellow()
                    );
                    println!("{}", "LLM stages will be skipped.".yellow());
                }
            }
        }
    }

    // Execute pipeline
    if !quiet {
        println!("\n{} {}", "Mode:".cyan(), pipeline.mode.as_str());
        println!("{} {}", "Stages:".cyan(), pipeline.stages.len());

        if let Some(ref id) = resume_run_id {
            println!("{} {}", "Resuming run:".cyan(), id);
        }

        println!();
    }

    let run = executor
        .execute(&pipeline, &path, &config, resume_run_id)
        .await?;

    // Load results
    let store = RunStore::new(&path);
    let findings = store.load_findings(run.run_id)?;
    let issues = store.load_issues(run.run_id)?;

    // JSON output mode
    if format == "json" {
        let output = serde_json::json!({
            "schema_version": "1.0.0",
            "run_id": run.run_id.to_string(),
            "completed": run.completed,
            "total_findings": findings.len(),
            "total_issues": issues.len(),
            "issues": issues.iter().map(|issue| {
                serde_json::json!({
                    "issue_id": issue.issue_id.to_string(),
                    "title": issue.title,
                    "severity": issue.severity.to_string(),
                    "confidence": issue.confidence,
                    "status": issue.status.as_str(),
                    "description": issue.description,
                    "affected_files": issue.affected_files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
                    "recommendations": issue.recommendations,
                    "cwe": issue.cwe,
                })
            }).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
        return Ok(());
    }

    // ── Text output mode ──────────────────────────────────────────────
    println!("\n{}", "=".repeat(60));
    println!("{}", "SCAN RESULTS".bold());
    println!("{}", "=".repeat(60));

    println!("{} {}", "Run ID:".cyan(), run.run_id);
    println!("{} .reap/runs/{}/", "Artifacts:".cyan(), run.run_id);

    // Summary counts
    println!(
        "\n{} {} findings, {} issues",
        "Summary:".bold(),
        findings.len(),
        issues.len(),
    );

    // ── Triaged Issues (primary output) ──────────────────────────────
    if !issues.is_empty() {
        println!("\n{}", "ISSUES (triaged):".bold());

        // Sort by severity
        let mut sorted_issues = issues.clone();
        sorted_issues.sort_by(|a, b| a.severity.cmp(&b.severity));

        for (i, issue) in sorted_issues.iter().enumerate() {
            let severity_colored = match issue.severity {
                Severity::Critical => issue.severity.to_string().red().bold(),
                Severity::High => issue.severity.to_string().red(),
                Severity::Medium => issue.severity.to_string().yellow(),
                Severity::Low => issue.severity.to_string().blue(),
                Severity::Informational => issue.severity.to_string().cyan(),
                Severity::Gas => issue.severity.to_string().green(),
            };

            let status_colored = match issue.status {
                reap_store::IssueStatus::Confirmed => "confirmed".green(),
                reap_store::IssueStatus::NeedsReview => "needs_review".yellow(),
                reap_store::IssueStatus::LikelyFp => "likely_fp".dimmed(),
                _ => issue.status.to_string().normal(),
            };

            println!(
                "\n{}. [{}] {} ({})",
                i + 1,
                severity_colored,
                issue.title.bold(),
                status_colored,
            );

            // Show primary location or affected files
            if let Some(ref loc) = issue.primary_location {
                println!(
                    "   {} {}:{}",
                    "Location:".dimmed(),
                    loc.file.display(),
                    loc.line
                );
            } else if !issue.affected_files.is_empty() {
                let files: Vec<String> = issue
                    .affected_files
                    .iter()
                    .map(|f| f.display().to_string())
                    .collect();
                println!("   {} {}", "Files:".dimmed(), files.join(", "));
            }

            // Confidence
            println!(
                "   {} {:.0}%",
                "Confidence:".dimmed(),
                issue.confidence * 100.0
            );

            // Brief description (truncated)
            let desc = if issue.description.len() > 120 {
                format!("{}...", &issue.description[..117])
            } else {
                issue.description.clone()
            };
            println!("   {}", desc.dimmed());

            // Recommendations (first one only in terminal)
            if let Some(rec) = issue.recommendations.first() {
                let rec_short = if rec.len() > 100 {
                    format!("{}...", &rec[..97])
                } else {
                    rec.clone()
                };
                println!("   {} {}", "Fix:".dimmed(), rec_short);
            }
        }
    }

    // ── Raw findings summary (compact) ───────────────────────────────
    if !findings.is_empty() {
        // Count by severity for the raw findings
        let critical = findings
            .iter()
            .filter(|f| f.severity == Severity::Critical)
            .count();
        let high = findings
            .iter()
            .filter(|f| f.severity == Severity::High)
            .count();
        let medium = findings
            .iter()
            .filter(|f| f.severity == Severity::Medium)
            .count();
        let low = findings
            .iter()
            .filter(|f| f.severity == Severity::Low)
            .count();
        let info = findings
            .iter()
            .filter(|f| f.severity == Severity::Informational)
            .count();
        let gas = findings
            .iter()
            .filter(|f| f.severity == Severity::Gas)
            .count();

        println!("\n{} ({} total)", "RAW FINDINGS:".bold(), findings.len());
        let mut parts = Vec::new();
        if critical > 0 {
            parts.push(format!("{} critical", critical));
        }
        if high > 0 {
            parts.push(format!("{} high", high));
        }
        if medium > 0 {
            parts.push(format!("{} medium", medium));
        }
        if low > 0 {
            parts.push(format!("{} low", low));
        }
        if info > 0 {
            parts.push(format!("{} info", info));
        }
        if gas > 0 {
            parts.push(format!("{} gas", gas));
        }
        println!("  {}", parts.join(", "));
    }

    // Print stage summary
    println!("\n{}", "STAGES:".bold());
    for stage in &run.stages {
        let status = match stage.status {
            reap_store::StageStatus::Completed => "OK".green(),
            reap_store::StageStatus::Failed => "FAIL".red(),
            reap_store::StageStatus::Skipped => "SKIP".yellow(),
            reap_store::StageStatus::Running => "...".cyan(),
            reap_store::StageStatus::Pending => "-".dimmed(),
        };
        let duration = stage
            .duration_ms
            .map(|d| format!("{}ms", d))
            .unwrap_or_default();
        println!(
            "  {} {:20} {}",
            status,
            stage.stage.as_str(),
            duration.dimmed()
        );
    }

    // Report paths
    println!("\n{}", "REPORTS:".bold());
    println!(
        "  {} .reap/runs/{}/stages/generate_report/report.md",
        "Markdown:".dimmed(),
        run.run_id
    );
    println!(
        "  {} .reap/runs/{}/stages/generate_report/report.json",
        "JSON:".dimmed(),
        run.run_id
    );

    // Generate standalone report if --report flag
    if report {
        let report_path = path.join("reap-report.md");
        let project = reap_core::Project::detect(&path)?;
        super::report::generate_markdown(&project, &findings, &issues, &report_path)?;
        println!("\n{} {}", "Report saved:".green(), report_path.display());
    }

    // Hint for next steps
    println!("\n{}", "NEXT STEPS:".bold());
    println!(
        "  {} reap report {}  - Generate standalone report",
        "$".dimmed(),
        path.display()
    );
    println!(
        "  {} reap scan {} --mode deep  - Run with verification",
        "$".dimmed(),
        path.display()
    );
    println!(
        "  {} reap scan {} --resume {}  - Resume this run",
        "$".dimmed(),
        path.display(),
        run.run_id
    );

    Ok(())
}
