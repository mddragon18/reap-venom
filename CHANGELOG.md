# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2025-07-16

Initial release.

### Added

- **CLI** with subcommands: `scan`, `report`, `chat`, `analyze`, `tui`, `init`,
  `doctor`, `auth`, `poc`
- **Pipeline engine** with fast/standard/deep modes and `--resume` support
- **Multi-tool orchestration** -- Slither, Aderyn, and built-in parser checks
  run in parallel with normalized, deduplicated output
- **AI triage** -- LLM-powered agents classify findings by severity and
  confidence with evidence-backed explanations
- **AI verification** -- deep mode verifies top-N issues with additional
  agent-driven code analysis
- **Structured tool calling** -- agents use `list_files`, `read_slice`, and
  `grep` tools via native function calling or JSON fallback
- **Budget management** -- configurable limits on LLM calls and tokens per run
- **Provider support** -- Groq, OpenAI, Gemini, Together, OpenRouter, Cerebras,
  SambaNova, GitHub Copilot, and any OpenAI-compatible endpoint
- **Fallback provider** -- automatic switch to a backup provider when the
  primary hits rate limits (e.g., Groq daily limit -> Copilot)
- **`reap auth`** -- interactive credential management with API key entry,
  GitHub OAuth device flow, status display, and logout
- **Artifact store** -- every run persisted under `.reap/runs/<id>/` with
  `run.json`, `findings.json`, `issues.json`, and per-stage artifacts
- **Report generation** -- Markdown and JSON output with CWE tags, evidence
  chains, and schema version `1.0.0`
- **Interactive TUI** -- ratatui-based interface with dashboard, issues list,
  findings list, detail views, and status toggling
- **Aderyn EVM version workaround** -- auto-retry with `cancun` when newer EVM
  versions cause panics
- **Solidity parser** -- tree-sitter-based parsing with 3 built-in checks
  (reentrancy patterns, unchecked calls, tx.origin usage)
