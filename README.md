# reap

AI-powered security CLI for auditing Solidity smart contracts.

`reap` runs a repeatable, evidence-first audit pipeline: collect findings from
static analysis tools, normalize across sources, triage with LLM agents, verify
top issues, and produce a defensible report -- all from your terminal.

## Features

- **Multi-tool orchestration** -- runs Slither, Aderyn, and built-in parser
  checks in a single pipeline; normalizes and deduplicates findings across tools
- **AI-powered triage** -- LLM agents classify, verify, and explain findings
  with evidence from the actual codebase
- **Evidence-first** -- every AI claim references concrete code locations or
  tool output; no unsupported assertions
- **Privacy-first** -- code stays on your machine; only targeted slices are sent
  to the LLM provider you choose
- **Free-tier viable** -- works with Groq, Cerebras, SambaNova, Gemini, and
  OpenRouter free tiers; GitHub Copilot as fallback
- **Reproducible runs** -- full audit trail stored under `.reap/` with artifact
  persistence and `--resume` support
- **Interactive TUI** -- browse triaged issues, toggle status, view evidence
- **Structured output** -- Markdown and JSON reports with CWE tags, severity,
  confidence, and evidence chains

## Quick Start

### Install

Requires Rust 1.85+ (edition 2024).

```bash
git clone https://github.com/reap-venom/reap-venom.git
cd reap-venom
cargo install --path .
```

The binary installs to `~/.cargo/bin/reap`.

### Authenticate

```bash
reap auth
```

Choose a provider and paste your API key, or log in with GitHub for Copilot
access. Credentials are stored locally in `~/.config/reap/auth.json`.

You can also set keys via environment variables:

```bash
export GROQ_API_KEY="gsk_..."
# or: OPENAI_API_KEY, GEMINI_API_KEY, CEREBRAS_API_KEY, etc.
```

### Configure (optional)

Create or edit `~/.config/reap/config.toml`:

```toml
[llm]
provider = "groq"                        # groq, openai, gemini, together, openrouter, cerebras, sambanova, copilot
# model = "llama-3.3-70b-versatile"      # optional: override the provider default
# fallback = "copilot"                   # optional: auto-switch when primary hits rate limits

[tools]
# slither_path = "slither"               # override if not on PATH
# aderyn_path = "aderyn"
```

If no config file exists, `reap` defaults to Groq with `llama-3.3-70b-versatile`.

### First Scan

```bash
reap scan ./my-protocol
```

## Usage

### Scan Modes

```bash
# Fast (default) -- static tools + AI triage
reap scan ./my-protocol

# Standard -- adds parser checks
reap scan ./my-protocol --mode standard

# Deep -- verifies top N issues with additional AI analysis
reap scan ./my-protocol --mode deep --top 3

# Tools only, no AI
reap scan ./my-protocol --no-ai
```

### Reports

```bash
reap report ./my-protocol                   # Markdown to stdout
reap report ./my-protocol --format json     # JSON (schema v1.0.0)
reap report ./my-protocol -o audit.md       # Write to file
```

### Interactive TUI

```bash
reap tui ./my-protocol
```

Keyboard shortcuts:

| Key | Action |
|-----|--------|
| `i` | Issues list (triaged) |
| `f` | Raw findings |
| `d` | Dashboard |
| `j`/`k` | Navigate |
| `Enter` | View detail |
| `t` | Toggle issue status |
| `?` | Help |
| `q` | Quit |

### Other Commands

```bash
reap init              # Interactive setup wizard
reap doctor            # Check which external tools are available
reap chat ./project    # Interactive AI chat with codebase tools
reap analyze file.sol  # Analyze a single Solidity file
reap auth              # Manage API keys and GitHub login
```

## External Tools

`reap` orchestrates external security tools as subprocesses. Install the ones you
want to use:

| Tool | License | Install |
|------|---------|---------|
| [Slither](https://github.com/crytic/slither) | AGPL-3.0 | `pip install slither-analyzer` |
| [Aderyn](https://github.com/Cyfrin/aderyn) | MIT | `cargo install aderyn` |
| [Mythril](https://github.com/Consensys/mythril) | MIT | `pip install mythril` (deep mode) |
| [Foundry](https://github.com/foundry-rs/foundry) | MIT/Apache-2.0 | `curl -L https://foundry.paradigm.xyz \| bash` |

Run `reap doctor` to check which tools are available on your system.

## Model Selection

Each provider has a hardcoded default model used when no override is set:

| Provider | Default Model |
|----------|--------------|
| Groq | `llama-3.3-70b-versatile` |
| OpenAI | `gpt-4o` |
| Gemini | `gemini-2.0-flash` |
| Copilot | `gpt-4o` |
| Together | `meta-llama/Llama-3.3-70B-Instruct-Turbo` |
| OpenRouter | `meta-llama/llama-3.3-70b-instruct:free` |
| Cerebras | `llama-3.3-70b` |
| SambaNova | `Meta-Llama-3.1-405B-Instruct` |

Override with `model = "..."` in your config file. All agents in a pipeline run
share the same provider and model.

## Output Formats

### JSON Schema

`reap scan --format json` and `reap report --format json` produce JSON with
`schema_version: "1.0.0"`:

```json
{
  "schema_version": "1.0.0",
  "run_id": "uuid",
  "date": "ISO-8601",
  "issues": [
    {
      "title": "...",
      "severity": "high",
      "status": "confirmed",
      "confidence": 0.85,
      "description": "...",
      "primary_location": { "file": "src/Game.sol", "line": 42 },
      "cwe": "CWE-841",
      "evidence": [],
      "recommendations": [],
      "tags": []
    }
  ],
  "stages": []
}
```

### Artifact Store

Every scan creates a run directory under `<project>/.reap/runs/<run_id>/`:

```
run.json          # Run manifest (config, tool versions, timestamps)
findings.json     # Raw findings from all tools
issues.json       # Triaged issues with evidence
stages/           # Per-stage artifacts (tool stdout, LLM transcripts)
```

Use `--resume <run_id>` to continue a previous run from where it left off.

## Architecture

See [ARCHITECTURE.md](ARCHITECTURE.md) for the system design.

### Crate Structure

| Crate | Purpose |
|-------|---------|
| `reap-core` | Config, Finding type, project detection, auth store |
| `reap-llm` | LLM provider abstraction, tool calling, agent runner, budget management |
| `reap-parser` | Tree-sitter Solidity parsing and pattern checks |
| `reap-tools` | External tool adapters (Slither, Aderyn, Mythril, Foundry) |
| `reap-store` | Artifact store, AuditRun, Issue, Evidence types |
| `reap-orchestrator` | Pipeline stages, normalization, deduplication, report generation |
| `reap-tui` | Terminal UI (ratatui) |

## Privacy & Security

- **No telemetry.** `reap` makes no network requests except to the LLM provider
  you configure.
- **Code stays local.** LLM agents receive code slices (specific line ranges
  requested via structured tool calls), not entire files or repositories.
- **Explicit credential management.** API keys are stored via `reap auth` in
  `~/.config/reap/auth.json` or read from environment variables. Keys are never
  logged, written to artifact files, or sent anywhere other than the configured
  provider's API.

## Licensing

`reap` is dual-licensed under [MIT](LICENSE-MIT) and
[Apache-2.0](LICENSE-APACHE).

`reap` invokes external tools (Slither, Aderyn, etc.) as subprocesses and parses
their output. It does not link against or distribute GPL/AGPL code. Users are
responsible for complying with each tool's license when installing and using
those tools.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for development setup and contribution
guidelines.
