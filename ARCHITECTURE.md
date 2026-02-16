# Architecture

This document describes the internal architecture of `reap`.

## Overview

`reap` is a Cargo workspace with 7 internal crates and a top-level binary. The
binary (`src/main.rs`) provides the CLI interface; all domain logic lives in the
crates.

```
                    ┌─────────────┐
                    │   CLI (src/) │
                    │  clap cmds   │
                    └──────┬──────┘
                           │
              ┌────────────┼────────────┐
              │            │            │
     ┌────────▼───┐  ┌─────▼─────┐  ┌──▼──────┐
     │ orchestrator│  │    tui    │  │  store   │
     │  pipeline   │  │  ratatui  │  │ artifact │
     └──┬───┬──┬──┘  └───────────┘  │  persist │
        │   │  │                     └──────────┘
   ┌────┘   │  └────┐
   │        │       │
┌──▼──┐  ┌──▼──┐ ┌──▼────┐
│tools│  │ llm │ │parser │
│sli/ │  │prov/│ │tree-  │
│ader │  │agent│ │sitter │
└─────┘  └─────┘ └───────┘
           │
      ┌────▼────┐
      │  core   │
      │ config  │
      │ finding │
      │ auth    │
      └─────────┘
```

## Crate Responsibilities

### `reap-core`

Foundation types shared across all other crates.

- **`Config`** -- loads `~/.config/reap/config.toml` via Figment, merges
  environment variables prefixed with `REAP_`
- **`LLMConfig`** -- provider name, model override, API key, max_tokens,
  temperature, fallback provider
- **`AuthStore`** -- persists API keys and OAuth tokens to
  `~/.config/reap/auth.json`; read by provider constructors
- **`Finding`** -- the canonical finding type used by all tools and the
  normalization layer
- **`Project`** -- detects project type (Foundry, Hardhat, bare Solidity)
  from directory contents

### `reap-llm`

LLM provider abstraction and agent execution.

- **`LLMProvider` trait** -- `complete()`, `stream()`, `complete_with_tools()`
- **`HttpProvider`** -- OpenAI-compatible HTTP client with `AuthStrategy`
  (static API key or Copilot session token). Constructor methods for each
  supported provider with hardcoded default models.
- **`CopilotAuth`** -- GitHub OAuth device flow, session token exchange
- **`AgentRunner`** -- executes multi-turn tool-calling loops. Takes an
  `AgentSpec` (system prompt, allowed tools, max iterations) and runs until
  the agent produces a final answer or the budget is exhausted.
- **`RepoTools`** -- `list_files`, `read_slice`, `grep` with path-safety
  enforcement (all paths validated against project root)
- **`BudgetManager`** -- thread-safe atomic counters for calls and tokens;
  shared across agents in a pipeline run
- **`ToolDefinition` / `ToolResponse`** -- structured tool calling via native
  function calling (Groq, OpenAI) or JSON fallback parsing

### `reap-parser`

Static analysis via tree-sitter.

- **`SolidityParser`** -- parses `.sol` files into tree-sitter ASTs
- **`ContractAnalyzer`** -- walks the AST and runs 3 built-in checks:
  reentrancy patterns, unchecked low-level calls, `tx.origin` usage

### `reap-tools`

Adapters for external security tools.

- **`ToolRunner` trait** -- `run(project_path)`, `run_file(file_path)`,
  `is_available()`
- **`SlitherRunner`** -- invokes Slither with `--json -`, parses JSON output
  into `Finding` structs. Auto-detects binary location.
- **`AderynRunner`** -- invokes Aderyn, parses Markdown report into findings.
  Includes EVM version retry workaround (retries with `cancun` when newer
  versions like `prague`/`osaka` cause panics).
- **`MythrilRunner`** -- Mythril integration (available in deep mode)
- **`FoundryRunner`** -- forge build/test execution (for PoC verification)

### `reap-store`

Persistence layer for audit runs.

- **`AuditRun`** -- top-level run state: ID, config snapshot, stage
  executions, findings, issues
- **`StageExecution`** -- per-stage state: kind, status (pending/running/
  done/failed/skipped), artifacts, timing
- **`Issue`** -- triaged finding with severity, confidence, status
  (open/confirmed/likely_fp/fixed/wont_fix/needs_review), evidence chain,
  CWE, recommendations
- **`Evidence`** -- concrete proof (code snippet, tool output reference,
  AI explanation) supporting an issue
- **`RunStore`** -- filesystem persistence under `<project>/.reap/runs/<id>/`

### `reap-orchestrator`

Pipeline execution engine.

- **`Pipeline`** -- ordered list of stages. Modes: fast (3 stages), standard
  (4 stages), deep (7 stages), custom.
- **`PipelineExecutor`** -- runs stages sequentially, handles resume (skips
  completed stages), manages provider fallback on rate limits
- **Built-in stages**: Slither, Aderyn, parser checks, normalization +
  dedup, AI triage, AI verification, report generation
- **`normalize_findings()`** -- merges findings from all sources,
  deduplicates by title + location similarity

### `reap-tui`

Terminal interface built on ratatui.

- **`App`** -- central state: current view, selected indices, loaded run data
- **Views**: Dashboard, Issues list, Findings list, Issue detail, Finding
  detail, Stages, Config, Help
- **Key handling**: vim-style navigation (`j`/`k`), view switching by key,
  status toggling (`t`)

## Data Flow

### Scan Pipeline

```
reap scan ./project --mode deep --top 3
         │
         ▼
  ┌──────────────┐
  │ Load config   │  config.toml + env vars + auth store
  └──────┬───────┘
         │
  ┌──────▼───────┐
  │ Create run    │  AuditRun with unique ID
  └──────┬───────┘
         │
  ┌──────▼───────┐
  │ Run Slither   │──▶ findings[]
  ├──────────────┤
  │ Run Aderyn    │──▶ findings[]
  ├──────────────┤
  │ Run Parser    │──▶ findings[]
  └──────┬───────┘
         │
  ┌──────▼───────┐
  │ Normalize +   │  Merge, dedup, assign IDs
  │ Deduplicate   │
  └──────┬───────┘
         │
  ┌──────▼───────┐
  │ AI Triage     │  AgentRunner with triage prompt
  │               │  Uses: list_files, read_slice, grep
  │               │  Output: Issue[] with severity + confidence
  └──────┬───────┘
         │  (deep mode only)
  ┌──────▼───────┐
  │ AI Verify     │  Verify top N issues
  │               │  Deeper code analysis per issue
  └──────┬───────┘
         │
  ┌──────▼───────┐
  │ Generate      │  Markdown or JSON report
  │ Report        │
  └──────────────┘
```

### Provider Fallback

When the primary provider returns a rate-limit error (HTTP 429 or daily
limit message), the executor checks `config.llm.fallback`. If configured
(e.g., `fallback = "copilot"`), it creates a new provider instance and
retries the current stage with that provider.

### Tool Calling Loop

```
AgentRunner.run()
  │
  ├─▶ Send system prompt + findings to LLM
  │
  ├─▶ LLM returns tool_calls (native or JSON)
  │   │
  │   ├─▶ Execute each tool call (list_files / read_slice / grep)
  │   │   └─▶ Path safety check: reject paths outside project root
  │   │
  │   ├─▶ Append tool results to history
  │   │
  │   └─▶ Loop (up to max_iterations or budget exhaustion)
  │
  └─▶ LLM returns final text response (parsed as structured output)
```

## Security Model

- External tools run as subprocesses with stdout/stderr capture
- LLM agents can only access files under the project root via `RepoTools`
- API keys are stored in `~/.config/reap/auth.json` (user-owned, 600 perms)
- No credentials are written to `.reap/` artifact directories
- No telemetry or analytics; no network calls except to the user's chosen
  LLM provider
