//! Pipeline executor - runs stages with caching and resumability

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use tracing::{error, info, warn};

use reap_core::{Config, Finding, Project};
use reap_store::{AuditRun, Issue, RunStore, StageExecution, StageKind};

use crate::{Pipeline, Stage, StageContext, StageResult};

/// Configuration for the pipeline executor
#[derive(Debug, Clone)]
pub struct ExecutorConfig {
    /// Whether to continue on stage failure
    pub continue_on_failure: bool,

    /// Timeout per stage in seconds (0 = no timeout)
    pub stage_timeout_secs: u64,

    /// Whether to save intermediate artifacts
    pub save_artifacts: bool,
}

impl Default for ExecutorConfig {
    fn default() -> Self {
        Self {
            continue_on_failure: false,
            stage_timeout_secs: 300, // 5 minutes default
            save_artifacts: true,
        }
    }
}

/// Pipeline executor
pub struct PipelineExecutor {
    /// Configuration
    config: ExecutorConfig,

    /// Stage implementations
    stages: Vec<Arc<dyn Stage>>,

    /// Optional LLM provider for stages that need it
    llm_provider: Option<Box<dyn reap_llm::LLMProvider>>,

    /// Fallback LLM provider (e.g. Copilot) when primary hits daily limits
    fallback_provider: Option<Box<dyn reap_llm::LLMProvider>>,
}

impl PipelineExecutor {
    /// Create a new executor
    pub fn new(config: ExecutorConfig) -> Self {
        Self {
            config,
            stages: Vec::new(),
            llm_provider: None,
            fallback_provider: None,
        }
    }

    /// Register a stage implementation
    pub fn register_stage(&mut self, stage: Arc<dyn Stage>) {
        self.stages.push(stage);
    }

    /// Set the LLM provider for LLM-based stages
    pub fn set_llm_provider(&mut self, provider: Box<dyn reap_llm::LLMProvider>) {
        self.llm_provider = Some(provider);
    }

    /// Set an explicit fallback LLM provider.
    pub fn set_fallback_provider(&mut self, provider: Box<dyn reap_llm::LLMProvider>) {
        self.fallback_provider = Some(provider);
    }

    /// Automatically detect if a fallback provider is configured and set it.
    /// Called lazily when the primary provider hits a daily limit.
    fn try_activate_fallback(&mut self, config: &Config) -> bool {
        if self.fallback_provider.is_some() {
            // Already have a fallback — just need to swap it into primary
            return true;
        }
        if let Some(fb) = reap_llm::create_fallback_provider(config) {
            eprintln!(
                "  [fallback] Activating {} as fallback provider (model: {})",
                fb.name(),
                fb.model()
            );
            self.fallback_provider = Some(fb);
            true
        } else {
            false
        }
    }

    /// Check if an error message indicates a daily token limit that warrants fallback.
    fn is_daily_limit_error(error: &str) -> bool {
        let lower = error.to_lowercase();
        lower.contains("daily token limit")
            || lower.contains("tokens per day")
            || lower.contains("(tpd)")
            || lower.contains("daily limit")
    }

    /// Get a stage implementation by kind
    fn get_stage(&self, kind: StageKind) -> Option<Arc<dyn Stage>> {
        self.stages.iter().find(|s| s.kind() == kind).cloned()
    }

    /// Execute a pipeline
    pub async fn execute(
        &mut self,
        pipeline: &Pipeline,
        project_path: &Path,
        app_config: &Config,
        resume_run_id: Option<uuid::Uuid>,
    ) -> Result<AuditRun> {
        // Initialize store
        let mut store = RunStore::new(project_path);

        // Start or resume run
        let mut run = if let Some(run_id) = resume_run_id {
            info!(run_id = %run_id, "Resuming audit run");
            store.resume_run(run_id)?
        } else {
            info!("Starting new audit run");
            store.start_run()?
        };

        // Detect project
        let project_path_buf = project_path.to_path_buf();
        let project = Project::detect(&project_path_buf)?;
        info!(project_type = %project.project_type, "Detected project");

        // Snapshot config
        run.config_snapshot.provider = app_config.llm.provider.clone();
        run.config_snapshot.model = app_config.llm.model.clone();

        // Accumulated state
        let mut all_findings: Vec<Finding> = Vec::new();
        let mut all_issues: Vec<Issue> = Vec::new();

        // Load existing findings/issues if resuming
        if resume_run_id.is_some() {
            all_findings = store.load_findings(run.run_id).unwrap_or_default();
            all_issues = store.load_issues(run.run_id).unwrap_or_default();
        }

        // Execute stages
        for stage_kind in &pipeline.stages {
            // Check if we should skip this stage
            if pipeline.skip_completed && run.stage_completed(*stage_kind) {
                info!(stage = stage_kind.as_str(), "Skipping completed stage");
                eprintln!("  [skip] {}", stage_kind.as_str());
                continue;
            }

            // Get stage implementation
            let stage_impl = match self.get_stage(*stage_kind) {
                Some(s) => s,
                None => {
                    warn!(
                        stage = stage_kind.as_str(),
                        "No implementation for stage, skipping"
                    );
                    eprintln!("  [skip] {} (no implementation)", stage_kind.as_str());
                    continue;
                }
            };

            // Create stage execution record
            let mut stage_exec = StageExecution::new(*stage_kind);
            stage_exec.start();

            info!(stage = stage_kind.as_str(), "Executing stage");
            eprint!("  [....] {} ", stage_kind.as_str());

            // Build context
            let mut ctx = StageContext {
                run: &mut run,
                store: &store,
                project: &project,
                config: app_config,
                findings: all_findings.clone(),
                issues: all_issues.clone(),
                llm_provider: self.llm_provider.as_deref(),
                verify_top_n: pipeline.verify_top_n,
            };

            // Execute stage (with optional timeout)
            let result = if self.config.stage_timeout_secs > 0 {
                let timeout = Duration::from_secs(self.config.stage_timeout_secs);
                match tokio::time::timeout(timeout, stage_impl.execute(&mut ctx)).await {
                    Ok(r) => r,
                    Err(_) => Err(anyhow::anyhow!(
                        "Stage timed out after {} seconds",
                        self.config.stage_timeout_secs
                    )),
                }
            } else {
                stage_impl.execute(&mut ctx).await
            };

            // Check if the error is a daily limit and we can retry with fallback
            let result = match &result {
                Err(e) if Self::is_daily_limit_error(&e.to_string()) => {
                    if self.try_activate_fallback(app_config) {
                        // Swap fallback into primary position for this and future stages
                        if let Some(fb) = self.fallback_provider.take() {
                            self.llm_provider = Some(fb);
                        }

                        eprintln!(
                            "\r  [retry] {} with fallback provider...",
                            stage_kind.as_str()
                        );

                        // Re-build context with new provider
                        let mut ctx2 = StageContext {
                            run: &mut run,
                            store: &store,
                            project: &project,
                            config: app_config,
                            findings: all_findings.clone(),
                            issues: all_issues.clone(),
                            llm_provider: self.llm_provider.as_deref(),
                            verify_top_n: pipeline.verify_top_n,
                        };

                        if self.config.stage_timeout_secs > 0 {
                            let timeout = Duration::from_secs(self.config.stage_timeout_secs);
                            match tokio::time::timeout(timeout, stage_impl.execute(&mut ctx2)).await
                            {
                                Ok(r) => r,
                                Err(_) => Err(anyhow::anyhow!(
                                    "Stage timed out after {} seconds",
                                    self.config.stage_timeout_secs
                                )),
                            }
                        } else {
                            stage_impl.execute(&mut ctx2).await
                        }
                    } else {
                        result
                    }
                }
                Ok(stage_result)
                    if !stage_result.success
                        && stage_result
                            .error
                            .as_ref()
                            .is_some_and(|e| Self::is_daily_limit_error(e)) =>
                {
                    if self.try_activate_fallback(app_config) {
                        if let Some(fb) = self.fallback_provider.take() {
                            self.llm_provider = Some(fb);
                        }

                        eprintln!(
                            "\r  [retry] {} with fallback provider...",
                            stage_kind.as_str()
                        );

                        let mut ctx2 = StageContext {
                            run: &mut run,
                            store: &store,
                            project: &project,
                            config: app_config,
                            findings: all_findings.clone(),
                            issues: all_issues.clone(),
                            llm_provider: self.llm_provider.as_deref(),
                            verify_top_n: pipeline.verify_top_n,
                        };

                        if self.config.stage_timeout_secs > 0 {
                            let timeout = Duration::from_secs(self.config.stage_timeout_secs);
                            match tokio::time::timeout(timeout, stage_impl.execute(&mut ctx2)).await
                            {
                                Ok(r) => r,
                                Err(_) => Err(anyhow::anyhow!(
                                    "Stage timed out after {} seconds",
                                    self.config.stage_timeout_secs
                                )),
                            }
                        } else {
                            stage_impl.execute(&mut ctx2).await
                        }
                    } else {
                        result
                    }
                }
                _ => result,
            };

            match result {
                Ok(stage_result) => {
                    if stage_result.success {
                        stage_exec.complete();
                        stage_exec.artifacts = stage_result.artifacts;

                        // Accumulate findings and issues
                        if stage_result.replaces_findings {
                            // Replace (used by normalize/dedupe stage)
                            all_findings = stage_result.findings;
                        } else {
                            // Extend (used by tool stages)
                            all_findings.extend(stage_result.findings);
                        }
                        if stage_result.replaces_issues {
                            // Replace (used by verify stage)
                            all_issues = stage_result.issues;
                        } else {
                            all_issues.extend(stage_result.issues);
                        }

                        let duration_str = stage_exec
                            .duration_ms
                            .map(|d| format!(" ({}ms)", d))
                            .unwrap_or_default();
                        eprintln!(
                            "\r  [ ok ] {} {}{}",
                            stage_kind.as_str(),
                            stage_result.summary,
                            duration_str
                        );

                        info!(
                            stage = stage_kind.as_str(),
                            summary = %stage_result.summary,
                            "Stage completed"
                        );
                    } else {
                        let error = stage_result
                            .error
                            .unwrap_or_else(|| "Unknown error".to_string());
                        stage_exec.fail(&error);

                        eprintln!("\r  [FAIL] {} {}", stage_kind.as_str(), error);
                        error!(stage = stage_kind.as_str(), error = %error, "Stage failed");

                        if !self.config.continue_on_failure {
                            run.add_stage(stage_exec);
                            run.fail(&error);
                            store.save_run(&run)?;
                            return Err(anyhow::anyhow!(
                                "Stage {} failed: {}",
                                stage_kind.as_str(),
                                error
                            ));
                        }
                    }
                }
                Err(e) => {
                    let error = e.to_string();
                    stage_exec.fail(&error);

                    eprintln!("\r  [FAIL] {} {}", stage_kind.as_str(), error);
                    error!(stage = stage_kind.as_str(), error = %error, "Stage error");

                    if !self.config.continue_on_failure {
                        run.add_stage(stage_exec);
                        run.fail(&error);
                        store.save_run(&run)?;
                        return Err(e);
                    }
                }
            }

            run.add_stage(stage_exec);

            // Save intermediate state
            if self.config.save_artifacts {
                store.save_run(&run)?;
                store.save_findings(run.run_id, &all_findings)?;
                if !all_issues.is_empty() {
                    store.save_issues(run.run_id, &all_issues)?;
                }
            }
        }

        // Mark run as complete
        run.complete();
        store.save_run(&run)?;

        // Final save
        store.save_findings(run.run_id, &all_findings)?;
        store.save_issues(run.run_id, &all_issues)?;

        info!(
            run_id = %run.run_id,
            findings = all_findings.len(),
            issues = all_issues.len(),
            "Audit run completed"
        );

        Ok(run)
    }
}

/// Builder for common pipeline setups
pub struct PipelineBuilder;

impl PipelineBuilder {
    /// Create an executor with default stages registered
    pub fn default_executor() -> PipelineExecutor {
        let mut executor = PipelineExecutor::new(ExecutorConfig::default());

        // Register built-in stages
        executor.register_stage(Arc::new(DetectProjectStage));
        executor.register_stage(Arc::new(IndexRepoStage));
        executor.register_stage(Arc::new(RunStaticToolsStage));
        executor.register_stage(Arc::new(NormalizeDedupStage));
        executor.register_stage(Arc::new(LlmTriageStage));
        executor.register_stage(Arc::new(VerifyTopIssuesStage));
        executor.register_stage(Arc::new(GenerateReportStage));

        executor
    }
}

// ============================================================================
// Built-in Stage Implementations
// ============================================================================

use async_trait::async_trait;

/// Stage: Detect project type and structure
struct DetectProjectStage;

#[async_trait]
impl Stage for DetectProjectStage {
    fn kind(&self) -> StageKind {
        StageKind::DetectProject
    }

    async fn execute(&self, ctx: &mut StageContext<'_>) -> Result<StageResult> {
        // Project is already detected in executor, just save the info
        let project_json = serde_json::to_string_pretty(&ctx.project)?;
        let artifact = ctx.save_artifact("stages/detect_project/project.json", &project_json)?;

        Ok(StageResult::success(format!(
            "Detected {} project with {} source dirs",
            ctx.project.project_type,
            ctx.project.src_dirs.len()
        ))
        .with_artifacts(vec![artifact]))
    }
}

/// Stage: Index repository files
struct IndexRepoStage;

#[async_trait]
impl Stage for IndexRepoStage {
    fn kind(&self) -> StageKind {
        StageKind::IndexRepo
    }

    async fn execute(&self, ctx: &mut StageContext<'_>) -> Result<StageResult> {
        use walkdir::WalkDir;

        let mut files = Vec::new();
        let project_root = &ctx.project.root;

        for src_dir in &ctx.project.src_dirs {
            let full_path = project_root.join(src_dir);
            if full_path.exists() {
                for entry in WalkDir::new(&full_path)
                    .follow_links(true)
                    .into_iter()
                    .filter_map(|e| e.ok())
                {
                    if entry.file_type().is_file()
                        && let Some(ext) = entry.path().extension()
                        && ext == "sol"
                        && let Ok(rel) = entry.path().strip_prefix(project_root)
                    {
                        files.push(rel.to_string_lossy().to_string());
                    }
                }
            }
        }

        let index = serde_json::json!({
            "solidity_files": files,
            "file_count": files.len(),
        });

        let artifact = ctx.save_artifact(
            "stages/index_repo/file_index.json",
            &serde_json::to_string_pretty(&index)?,
        )?;

        Ok(
            StageResult::success(format!("Indexed {} Solidity files", files.len()))
                .with_artifacts(vec![artifact]),
        )
    }
}

/// Stage: Run static analysis tools
struct RunStaticToolsStage;

#[async_trait]
impl Stage for RunStaticToolsStage {
    fn kind(&self) -> StageKind {
        StageKind::RunStaticTools
    }

    async fn execute(&self, ctx: &mut StageContext<'_>) -> Result<StageResult> {
        use reap_tools::{Aderyn, Slither, ToolRunner};

        let mut all_findings = Vec::new();
        let mut artifacts = Vec::new();

        // Try Slither
        let slither = if let Some(path) = &ctx.config.tools.slither_path {
            Slither::with_path(path.clone())
        } else {
            Slither::new()
        };

        info!(path = %slither.binary_path().display(), "Checking Slither availability");
        if slither.is_available().await {
            info!("Running Slither");

            match slither.run(&ctx.project.root).await {
                Ok(output) => {
                    // Save raw output
                    let tool_dir = ctx.tool_dir(StageKind::RunStaticTools, "slither")?;
                    std::fs::write(tool_dir.join("stdout.txt"), &output.stdout)?;
                    std::fs::write(tool_dir.join("stderr.txt"), &output.stderr)?;

                    artifacts.push("stages/run_static_tools/slither/stdout.txt".to_string());

                    if !output.success && output.findings.is_empty() {
                        warn!("Slither exited with error");
                        eprintln!(
                            "  [warn] Slither failed: {}",
                            output
                                .stderr
                                .lines()
                                .take(3)
                                .collect::<Vec<_>>()
                                .join(" | ")
                        );
                    }

                    let findings_count = output.findings.len();
                    all_findings.extend(output.findings);
                    info!(findings = findings_count, "Slither completed");
                }
                Err(e) => {
                    warn!(error = %e, "Slither failed");
                }
            }
        } else {
            warn!("Slither not available");
        }

        // Try Aderyn
        let aderyn = Aderyn::new();

        if aderyn.is_available().await {
            info!("Running Aderyn");

            match aderyn.run(&ctx.project.root).await {
                Ok(output) => {
                    let tool_dir = ctx.tool_dir(StageKind::RunStaticTools, "aderyn")?;
                    std::fs::write(tool_dir.join("stdout.txt"), &output.stdout)?;
                    std::fs::write(tool_dir.join("stderr.txt"), &output.stderr)?;

                    artifacts.push("stages/run_static_tools/aderyn/stdout.txt".to_string());

                    if !output.success {
                        // Aderyn exited with an error.  Common cause: cyfrin-foundry-config
                        // panics on unknown EVM versions like "prague" / "osaka".
                        let hint = if output.stderr.contains("Unknown evm version")
                            || output.stderr.contains("foundry config error")
                        {
                            " (foundry.toml has an EVM version Aderyn doesn't support yet)"
                        } else {
                            ""
                        };
                        warn!("Aderyn exited with error{}", hint);
                        eprintln!(
                            "  [warn] Aderyn failed{}: {}",
                            hint,
                            output
                                .stderr
                                .lines()
                                .take(3)
                                .collect::<Vec<_>>()
                                .join(" | ")
                        );
                    }

                    let findings_count = output.findings.len();
                    all_findings.extend(output.findings);
                    info!(findings = findings_count, "Aderyn completed");
                }
                Err(e) => {
                    warn!(error = %e, "Aderyn failed");
                }
            }
        } else {
            warn!("Aderyn not available");
        }

        Ok(StageResult::success(format!(
            "Found {} findings from static tools",
            all_findings.len()
        ))
        .with_artifacts(artifacts)
        .with_findings(all_findings))
    }
}

/// Stage: Normalize and deduplicate findings
struct NormalizeDedupStage;

#[async_trait]
impl Stage for NormalizeDedupStage {
    fn kind(&self) -> StageKind {
        StageKind::NormalizeDedup
    }

    async fn execute(&self, ctx: &mut StageContext<'_>) -> Result<StageResult> {
        use crate::normalize::{dedupe_findings, normalize_findings};

        let normalized = normalize_findings(&ctx.findings, &ctx.project.root);
        let deduped = dedupe_findings(normalized);

        let original_count = ctx.findings.len();
        let deduped_count = deduped.len();

        // Save normalized findings
        let artifact = ctx.save_artifact(
            "stages/normalize_dedup/normalized.json",
            &serde_json::to_string_pretty(&deduped)?,
        )?;

        Ok(StageResult::success(format!(
            "Normalized {} -> {} findings ({} duplicates removed)",
            original_count,
            deduped_count,
            original_count.saturating_sub(deduped_count)
        ))
        .with_artifacts(vec![artifact])
        .with_findings(deduped)
        .replacing_findings()) // Replace, don't append
    }
}

// ============================================================================
// LLM Triage Stage
// ============================================================================

/// Stage: LLM-based triage of normalized findings
struct LlmTriageStage;

#[async_trait]
impl Stage for LlmTriageStage {
    fn kind(&self) -> StageKind {
        StageKind::LlmTriage
    }

    async fn execute(&self, ctx: &mut StageContext<'_>) -> Result<StageResult> {
        let provider = match ctx.llm_provider {
            Some(p) => p,
            None => {
                warn!("No LLM provider available, skipping triage");
                return Ok(StageResult::failure("No LLM provider configured"));
            }
        };

        if ctx.findings.is_empty() {
            return Ok(StageResult::success("No findings to triage").with_issues(Vec::new()));
        }

        info!(findings = ctx.findings.len(), "Triaging findings with LLM");

        // Build the triage prompt with findings summary
        let findings_summary = ctx
            .findings
            .iter()
            .take(50) // Cap at 50 findings to stay within context limits
            .enumerate()
            .map(|(i, f)| {
                format!(
                    "{}. [{}] {} ({})\n   File: {}:{}\n   Source: {}\n   {}",
                    i + 1,
                    f.severity,
                    f.title,
                    f.id,
                    f.file.display(),
                    f.line
                        .map(|l| l.to_string())
                        .unwrap_or_else(|| "?".to_string()),
                    f.source,
                    f.description.chars().take(200).collect::<String>(),
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        let user_msg = format!(
            "Here are {} normalized findings from static analysis.\n\
             Please triage them into issues, identify duplicates, and assess severity.\n\n\
             FINDINGS:\n\n{}\n\n\
             Respond with a JSON object matching the TriageOutput schema.",
            ctx.findings.len(),
            findings_summary,
        );

        // Use the agent runner
        // Budget is conservative to work within free-tier TPM limits (e.g. Groq 12k TPM)
        let budget = reap_llm::BudgetManager::new(reap_llm::BudgetConfig {
            max_calls: 3,
            max_tokens: 20_000,
            max_per_agent_calls: 3,
            ..Default::default()
        });
        let runner = reap_llm::AgentRunner::new(provider, &budget, None);
        let spec = reap_llm::AgentSpec::triage();

        let output = runner.run::<reap_llm::TriageOutput>(&spec, &user_msg).await;

        match output {
            Ok(agent_output) => {
                let triage = agent_output.result;

                // Save triage artifacts
                let request_artifact = ctx.save_artifact(
                    "stages/llm_triage/triage_request.json",
                    &serde_json::to_string_pretty(&serde_json::json!({
                        "findings_count": ctx.findings.len(),
                        "prompt_length": user_msg.len(),
                    }))?,
                )?;
                let response_artifact = ctx.save_artifact(
                    "stages/llm_triage/triage_response.json",
                    &serde_json::to_string_pretty(&triage)?,
                )?;

                // Convert TriagedIssues to store Issues
                let issues: Vec<reap_store::Issue> = triage
                    .issues
                    .iter()
                    .map(|ti| {
                        let severity = match ti.severity.to_lowercase().as_str() {
                            "critical" => reap_core::Severity::Critical,
                            "high" => reap_core::Severity::High,
                            "medium" => reap_core::Severity::Medium,
                            "low" => reap_core::Severity::Low,
                            "gas" => reap_core::Severity::Gas,
                            _ => reap_core::Severity::Informational,
                        };

                        let confidence = match ti.confidence.to_lowercase().as_str() {
                            "high" => 0.9,
                            "medium" => 0.7,
                            "low" => 0.4,
                            _ => 0.5,
                        };

                        let status = match ti.status.to_lowercase().as_str() {
                            "likely_fp" => reap_store::IssueStatus::LikelyFp,
                            "confirmed" => reap_store::IssueStatus::Confirmed,
                            "needs_verification" | "needs_review" => {
                                reap_store::IssueStatus::NeedsReview
                            }
                            _ => reap_store::IssueStatus::Open,
                        };

                        let mut issue =
                            reap_store::Issue::new(&ti.title, &ti.description, severity)
                                .with_confidence(confidence);
                        issue.set_status(status);
                        issue.add_recommendation(&ti.recommendation);
                        issue.add_tag(format!("triage_id:{}", ti.id));

                        // Link related findings
                        for rf_id in &ti.related_findings {
                            if let Ok(uuid) = uuid::Uuid::parse_str(rf_id) {
                                issue.add_related_finding(uuid);
                            }
                        }

                        // Parse evidence references as affected files
                        for ev in &ti.evidence {
                            if let Some((file, _line)) = ev.split_once(':') {
                                let path = std::path::PathBuf::from(file);
                                if !issue.affected_files.contains(&path) {
                                    issue.affected_files.push(path);
                                }
                            }
                        }

                        issue
                    })
                    .collect();

                let issue_count = issues.len();
                let dup_count = triage.duplicates.len();

                info!(
                    issues = issue_count,
                    duplicates = dup_count,
                    calls = agent_output.calls_used,
                    "Triage completed"
                );

                Ok(StageResult::success(format!(
                    "Triaged into {} issues ({} duplicate groups identified)",
                    issue_count, dup_count
                ))
                .with_artifacts(vec![request_artifact, response_artifact])
                .with_issues(issues))
            }
            Err(e) => {
                warn!(error = %e, "Triage agent failed");
                // Save error artifact
                let _ = ctx.save_artifact("stages/llm_triage/error.txt", &e.to_string());
                Ok(StageResult::failure(format!("Triage failed: {}", e)))
            }
        }
    }
}

// ============================================================================
// Verify Top Issues Stage
// ============================================================================

/// Stage: Verify top N issues with deeper analysis
struct VerifyTopIssuesStage;

#[async_trait]
impl Stage for VerifyTopIssuesStage {
    fn kind(&self) -> StageKind {
        StageKind::VerifyTopIssues
    }

    async fn execute(&self, ctx: &mut StageContext<'_>) -> Result<StageResult> {
        let provider = match ctx.llm_provider {
            Some(p) => p,
            None => {
                warn!("No LLM provider available, skipping verification");
                return Ok(StageResult::failure("No LLM provider configured"));
            }
        };

        let verify_n = ctx.verify_top_n;
        if verify_n == 0 || ctx.issues.is_empty() {
            return Ok(StageResult::success(
                "No issues to verify (verify_top_n=0 or no issues)",
            ));
        }

        // Sort issues by severity (Critical first) then confidence (highest first)
        let mut issues_to_verify = ctx.issues.clone();
        issues_to_verify.sort_by(|a, b| {
            a.severity.cmp(&b.severity).then(
                b.confidence
                    .partial_cmp(&a.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
        });
        issues_to_verify.truncate(verify_n);

        info!(count = issues_to_verify.len(), "Verifying top issues");

        let budget = reap_llm::BudgetManager::new(reap_llm::BudgetConfig {
            max_calls: 12,
            max_tokens: 50_000,
            max_per_agent_calls: 4,
            ..Default::default()
        });
        let repo_tools = reap_llm::RepoTools::new(&ctx.project.root);
        let mut artifacts = Vec::new();
        let mut updated_issues = ctx.issues.clone();

        for (i, issue) in issues_to_verify.iter().enumerate() {
            eprintln!(
                "    verifying {}/{}: {}",
                i + 1,
                issues_to_verify.len(),
                issue.title
            );
            let runner = reap_llm::AgentRunner::new(provider, &budget, Some(&repo_tools));
            let spec = reap_llm::AgentSpec::verifier();

            let user_msg = format!(
                "Verify this security issue:\n\n\
                 Title: {}\n\
                 Severity: {}\n\
                 Confidence: {:.1}\n\
                 Description: {}\n\
                 Affected files: {}\n\n\
                 Use the tools to read the relevant code and determine if this is a true positive.\n\
                 Respond with a VerifierVerdict JSON.",
                issue.title,
                issue.severity,
                issue.confidence,
                issue.description,
                issue
                    .affected_files
                    .iter()
                    .map(|f| f.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            );

            match runner
                .run::<reap_llm::VerifierVerdict>(&spec, &user_msg)
                .await
            {
                Ok(agent_output) => {
                    let verdict = agent_output.result;

                    // Save verification artifact
                    let artifact_path = format!("stages/verify_top_issues/issue_{}.json", i);
                    if let Ok(art) = ctx.save_artifact(
                        &artifact_path,
                        &serde_json::to_string_pretty(&verdict).unwrap_or_default(),
                    ) {
                        artifacts.push(art);
                    }

                    // Apply verdict to the issue in our updated list
                    if let Some(target) = updated_issues
                        .iter_mut()
                        .find(|is| is.issue_id == issue.issue_id)
                    {
                        target.adjust_confidence(verdict.confidence_delta, &verdict.reasoning);

                        match verdict.verdict.as_str() {
                            "confirmed" => target.set_status(reap_store::IssueStatus::Confirmed),
                            "likely_fp" => target.set_status(reap_store::IssueStatus::LikelyFp),
                            _ => target.set_status(reap_store::IssueStatus::NeedsReview),
                        }

                        info!(
                            issue = %issue.title,
                            verdict = %verdict.verdict,
                            delta = verdict.confidence_delta,
                            "Verification complete"
                        );
                    }
                }
                Err(e) => {
                    warn!(issue = %issue.title, error = %e, "Verification failed for issue");
                }
            }

            // Check budget before next iteration
            if !budget.has_budget() {
                warn!("Budget exhausted, stopping verification");
                break;
            }
        }

        let verified_count = artifacts.len();

        Ok(StageResult::success(format!(
            "Verified {} of {} top issues",
            verified_count, verify_n
        ))
        .with_artifacts(artifacts)
        .with_issues(updated_issues)
        .replacing_issues())
    }
}

// ============================================================================
// Generate Report Stage
// ============================================================================

/// Stage: Generate final audit report
struct GenerateReportStage;

#[async_trait]
impl Stage for GenerateReportStage {
    fn kind(&self) -> StageKind {
        StageKind::GenerateReport
    }

    async fn execute(&self, ctx: &mut StageContext<'_>) -> Result<StageResult> {
        let mut artifacts = Vec::new();

        // Build report markdown
        let report = self.build_report(ctx);

        // Save markdown report
        let md_artifact = ctx.save_artifact("stages/generate_report/report.md", &report)?;
        artifacts.push(md_artifact);

        // Save JSON report with stable schema
        let json_report = serde_json::json!({
            "schema_version": "1.0.0",
            "run_id": ctx.run.run_id.to_string(),
            "project": ctx.project.name,
            "project_type": ctx.project.project_type.to_string(),
            "date": chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            "summary": {
                "total_findings": ctx.findings.len(),
                "total_issues": ctx.issues.len(),
                "issues_by_severity": {
                    "critical": ctx.issues.iter().filter(|i| i.severity == reap_core::Severity::Critical).count(),
                    "high": ctx.issues.iter().filter(|i| i.severity == reap_core::Severity::High).count(),
                    "medium": ctx.issues.iter().filter(|i| i.severity == reap_core::Severity::Medium).count(),
                    "low": ctx.issues.iter().filter(|i| i.severity == reap_core::Severity::Low).count(),
                    "informational": ctx.issues.iter().filter(|i| i.severity == reap_core::Severity::Informational).count(),
                    "gas": ctx.issues.iter().filter(|i| i.severity == reap_core::Severity::Gas).count(),
                },
                "issues_by_status": {
                    "open": ctx.issues.iter().filter(|i| i.status == reap_store::IssueStatus::Open).count(),
                    "confirmed": ctx.issues.iter().filter(|i| i.status == reap_store::IssueStatus::Confirmed).count(),
                    "likely_fp": ctx.issues.iter().filter(|i| i.status == reap_store::IssueStatus::LikelyFp).count(),
                    "needs_review": ctx.issues.iter().filter(|i| i.status == reap_store::IssueStatus::NeedsReview).count(),
                },
            },
            "issues": ctx.issues.iter().map(|issue| {
                serde_json::json!({
                    "issue_id": issue.issue_id.to_string(),
                    "title": issue.title,
                    "description": issue.description,
                    "severity": issue.severity.to_string(),
                    "confidence": issue.confidence,
                    "status": issue.status.as_str(),
                    "primary_location": issue.primary_location.as_ref().map(|loc| {
                        serde_json::json!({
                            "file": loc.file.display().to_string(),
                            "line": loc.line,
                        })
                    }),
                    "affected_files": issue.affected_files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
                    "recommendations": issue.recommendations,
                    "cwe": issue.cwe,
                    "evidence": issue.evidence.iter().map(|e| {
                        serde_json::json!({
                            "kind": e.kind.as_str(),
                            "artifact": e.artifact_ref.path.display().to_string(),
                            "description": e.description,
                            "confidence_contribution": e.confidence_contribution,
                        })
                    }).collect::<Vec<_>>(),
                    "related_finding_ids": issue.related_findings.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
                    "tags": issue.tags,
                })
            }).collect::<Vec<_>>(),
            "stages": ctx.run.stages.iter().map(|s| {
                serde_json::json!({
                    "stage": s.stage.as_str(),
                    "status": format!("{:?}", s.status).to_lowercase(),
                    "duration_ms": s.duration_ms,
                })
            }).collect::<Vec<_>>(),
        });
        let json_artifact = ctx.save_artifact(
            "stages/generate_report/report.json",
            &serde_json::to_string_pretty(&json_report)?,
        )?;
        artifacts.push(json_artifact);

        Ok(StageResult::success(format!(
            "Generated report: {} issues, {} findings",
            ctx.issues.len(),
            ctx.findings.len(),
        ))
        .with_artifacts(artifacts))
    }
}

impl GenerateReportStage {
    fn build_report(&self, ctx: &StageContext<'_>) -> String {
        let mut report = String::new();

        report.push_str(&format!(
            "# Security Audit Report: {}\n\n",
            ctx.project.name
        ));
        report.push_str(&format!("**Project type:** {}\n", ctx.project.project_type));
        report.push_str(&format!("**Run ID:** {}\n", ctx.run.run_id));
        report.push_str(&format!(
            "**Date:** {}\n",
            chrono::Utc::now().format("%Y-%m-%d %H:%M UTC")
        ));
        report.push_str("**Tool:** reap-venom v0.1.0\n\n");

        // Summary table
        report.push_str("## Summary\n\n");
        report.push_str("| Metric | Count |\n|--------|-------|\n");
        report.push_str(&format!(
            "| Total Findings (raw) | {} |\n",
            ctx.findings.len()
        ));
        report.push_str(&format!("| Issues (triaged) | {} |\n", ctx.issues.len()));

        let sev_counts: Vec<(&str, usize)> = vec![
            (
                "Critical",
                ctx.issues
                    .iter()
                    .filter(|i| i.severity == reap_core::Severity::Critical)
                    .count(),
            ),
            (
                "High",
                ctx.issues
                    .iter()
                    .filter(|i| i.severity == reap_core::Severity::High)
                    .count(),
            ),
            (
                "Medium",
                ctx.issues
                    .iter()
                    .filter(|i| i.severity == reap_core::Severity::Medium)
                    .count(),
            ),
            (
                "Low",
                ctx.issues
                    .iter()
                    .filter(|i| i.severity == reap_core::Severity::Low)
                    .count(),
            ),
            (
                "Informational",
                ctx.issues
                    .iter()
                    .filter(|i| i.severity == reap_core::Severity::Informational)
                    .count(),
            ),
            (
                "Gas",
                ctx.issues
                    .iter()
                    .filter(|i| i.severity == reap_core::Severity::Gas)
                    .count(),
            ),
        ];
        for (label, count) in &sev_counts {
            if *count > 0 {
                report.push_str(&format!("| {} | {} |\n", label, count));
            }
        }
        report.push('\n');

        // Status summary
        let status_counts: Vec<(&str, usize)> = vec![
            (
                "Confirmed",
                ctx.issues
                    .iter()
                    .filter(|i| i.status == reap_store::IssueStatus::Confirmed)
                    .count(),
            ),
            (
                "Needs Review",
                ctx.issues
                    .iter()
                    .filter(|i| i.status == reap_store::IssueStatus::NeedsReview)
                    .count(),
            ),
            (
                "Open",
                ctx.issues
                    .iter()
                    .filter(|i| i.status == reap_store::IssueStatus::Open)
                    .count(),
            ),
            (
                "Likely FP",
                ctx.issues
                    .iter()
                    .filter(|i| i.status == reap_store::IssueStatus::LikelyFp)
                    .count(),
            ),
        ];
        let has_status_data = status_counts.iter().any(|(_, c)| *c > 0);
        if has_status_data {
            report.push_str("| Status | Count |\n|--------|-------|\n");
            for (label, count) in &status_counts {
                if *count > 0 {
                    report.push_str(&format!("| {} | {} |\n", label, count));
                }
            }
            report.push('\n');
        }

        // Issues detail
        if !ctx.issues.is_empty() {
            report.push_str("## Issues\n\n");

            // Sort by severity (Critical first)
            let mut sorted_issues = ctx.issues.clone();
            sorted_issues.sort_by(|a, b| a.severity.cmp(&b.severity));

            for (i, issue) in sorted_issues.iter().enumerate() {
                // Header with severity badge and status
                report.push_str(&format!(
                    "### {}. [{}] {} ({})\n\n",
                    i + 1,
                    issue.severity,
                    issue.title,
                    issue.status,
                ));

                // Confidence
                report.push_str(&format!(
                    "**Confidence:** {:.0}%\n\n",
                    issue.confidence * 100.0
                ));

                // CWE if available
                if let Some(ref cwe) = issue.cwe {
                    report.push_str(&format!("**CWE:** {}\n\n", cwe));
                }

                // Primary location
                if let Some(ref loc) = issue.primary_location {
                    report.push_str(&format!(
                        "**Location:** `{}:{}`\n\n",
                        loc.file.display(),
                        loc.line
                    ));
                }

                // Description
                report.push_str(&format!("{}\n\n", issue.description));

                // Affected files
                if !issue.affected_files.is_empty() {
                    report.push_str("**Affected files:**\n");
                    for f in &issue.affected_files {
                        report.push_str(&format!("- `{}`\n", f.display()));
                    }
                    report.push('\n');
                }

                // Evidence section
                if !issue.evidence.is_empty() {
                    report.push_str("**Evidence:**\n");
                    for ev in &issue.evidence {
                        let desc = ev.description.as_deref().unwrap_or("(no description)");
                        report.push_str(&format!(
                            "- [{}] {} (artifact: `{}`)\n",
                            ev.kind.as_str(),
                            desc,
                            ev.artifact_ref.path.display(),
                        ));
                    }
                    report.push('\n');
                }

                // Related findings cross-reference
                if !issue.related_findings.is_empty() {
                    let related_details: Vec<String> = issue
                        .related_findings
                        .iter()
                        .filter_map(|fid| {
                            ctx.findings.iter().find(|f| f.id == *fid).map(|f| {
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
                        report.push_str("**Related findings:**\n");
                        for detail in &related_details {
                            report.push_str(&format!("- {}\n", detail));
                        }
                        report.push('\n');
                    }
                }

                // Recommendations
                if !issue.recommendations.is_empty() {
                    report.push_str("**Recommendations:**\n");
                    for rec in &issue.recommendations {
                        report.push_str(&format!("- {}\n", rec));
                    }
                    report.push('\n');
                }

                report.push_str("---\n\n");
            }
        }

        // Findings appendix
        if !ctx.findings.is_empty() {
            report.push_str("## Appendix: Raw Findings\n\n");
            report.push_str("| # | Severity | Title | File | Source |\n");
            report.push_str("|---|----------|-------|------|--------|\n");

            for (i, f) in ctx.findings.iter().take(100).enumerate() {
                report.push_str(&format!(
                    "| {} | {} | {} | `{}:{}` | {} |\n",
                    i + 1,
                    f.severity,
                    f.title.chars().take(60).collect::<String>(),
                    f.file.display(),
                    f.line
                        .map(|l| l.to_string())
                        .unwrap_or_else(|| "?".to_string()),
                    f.source,
                ));
            }
            if ctx.findings.len() > 100 {
                report.push_str(&format!(
                    "\n*...and {} more findings*\n",
                    ctx.findings.len() - 100
                ));
            }
        }

        // Footer
        report.push_str("\n---\n*Generated by reap-venom*\n");

        report
    }
}
