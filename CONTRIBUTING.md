# Contributing to reap

Thank you for considering contributing to reap. This document covers the
development setup, coding conventions, and submission process.

## Development Setup

### Prerequisites

- Rust 1.85+ (edition 2024)
- For running full scans: Slither (`pip install slither-analyzer`) and/or
  Aderyn (`cargo install aderyn`)

### Building

```bash
git clone https://github.com/reap-venom/reap-venom.git
cd reap-venom
cargo build
```

### Running Tests

```bash
cargo test --workspace
```

### Installing Locally

```bash
cargo install --path .
# Binary goes to ~/.cargo/bin/reap
```

## Project Structure

The project is a Cargo workspace with 7 internal crates:

```
reap-venom/
├── src/                    # CLI binary (clap commands)
│   ├── main.rs
│   └── commands/
├── crates/
│   ├── core/               # Config, Finding type, auth store
│   ├── llm/                # LLM providers, tool calling, agents
│   ├── parser/             # Tree-sitter Solidity parsing
│   ├── tools/              # External tool adapters
│   ├── store/              # Artifact persistence
│   ├── orchestrator/       # Pipeline stages, normalization, reports
│   └── tui/                # Terminal UI
```

## Coding Conventions

- Run `cargo check` and `cargo test --workspace` before submitting.
  Both must pass with zero errors.
- Use `anyhow::Result` for application-level errors, `thiserror` for
  library-level error types.
- Prefer `tracing` macros (`tracing::info!`, `tracing::warn!`) over
  `println!` for diagnostic output. User-facing output uses `colored` +
  `println!`.
- All LLM interactions must go through the `LLMProvider` trait. Do not
  make direct HTTP calls to LLM APIs outside `crates/llm/`.
- External tools are invoked as subprocesses only. Do not link against or
  import code from GPL/AGPL-licensed tools.

## Security Constraints

- **No external traversal.** The tool must not read files outside the
  target project directory and its own config directory (`~/.config/reap/`).
- **No silent credential access.** Never read tokens from other
  applications' config directories (e.g., `~/.config/github-copilot/`).
  All credentials must come through explicit `reap auth` or environment
  variables.
- **No secrets in artifacts.** API keys, tokens, and other credentials
  must never appear in `.reap/` artifact files or log output.

## Submitting Changes

1. Fork the repository and create a branch from `master`.
2. Make your changes. Add or update tests as appropriate.
3. Ensure `cargo check` and `cargo test --workspace` pass.
4. Open a pull request with a clear description of the change and its
   motivation.

## Reporting Issues

Use GitHub Issues. Include:

- Steps to reproduce
- Expected vs. actual behavior
- Output of `reap doctor` (if relevant)
- Rust version (`rustc --version`)

## License

By contributing, you agree that your contributions will be dual-licensed
under MIT and Apache-2.0, consistent with the project's existing license.
