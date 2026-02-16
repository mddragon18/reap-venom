use reap_core::{Contract, Finding, FindingSource, Severity, StateMutability, Visibility};
use std::path::Path;

use crate::SolidityParser;

/// Analyzer for basic vulnerability patterns
pub struct ContractAnalyzer {
    parser: SolidityParser,
}

/// Result of contract analysis
#[derive(Debug)]
pub struct AnalysisResult {
    pub contracts: Vec<Contract>,
    pub findings: Vec<Finding>,
}

impl ContractAnalyzer {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            parser: SolidityParser::new()?,
        })
    }

    /// Analyze a Solidity file
    pub fn analyze_file(&mut self, path: &Path) -> anyhow::Result<AnalysisResult> {
        let source = std::fs::read_to_string(path)?;
        self.analyze(&source, path)
    }

    /// Analyze Solidity source code
    pub fn analyze(&mut self, source: &str, path: &Path) -> anyhow::Result<AnalysisResult> {
        let parsed = self.parser.parse(source, path)?;
        let mut findings = Vec::new();

        // Run basic checks
        findings.extend(self.check_floating_pragma(source, path));
        findings.extend(self.check_dangerous_functions(source, path, &parsed.contracts));
        findings.extend(self.check_visibility_issues(&parsed.contracts, path));

        Ok(AnalysisResult {
            contracts: parsed.contracts,
            findings,
        })
    }

    fn check_floating_pragma(&self, source: &str, path: &Path) -> Vec<Finding> {
        let mut findings = Vec::new();

        for (line_num, line) in source.lines().enumerate() {
            if line.contains("pragma solidity") {
                // Check for floating pragma (^, >, >=)
                if line.contains('^') || line.contains(">=") || line.contains('>') {
                    findings.push(
                        Finding::new(
                            "Floating Pragma",
                            "Contract uses a floating pragma which may result in being compiled with an unintended version.",
                            Severity::Informational,
                            FindingSource::ReapVenom { check: "floating-pragma".to_string() },
                            path.to_path_buf(),
                        )
                        .at_line(line_num + 1)
                        .with_snippet(line.trim().to_string())
                        .with_suggestion("Lock the pragma to a specific version: pragma solidity 0.8.20;")
                    );
                }
            }
        }

        findings
    }

    fn check_dangerous_functions(
        &self,
        source: &str,
        path: &Path,
        _contracts: &[Contract],
    ) -> Vec<Finding> {
        let mut findings = Vec::new();
        let dangerous_patterns = [
            ("selfdestruct", "selfdestruct", Severity::High, "CWE-749"),
            ("suicide", "suicide (deprecated)", Severity::High, "CWE-749"),
            ("delegatecall", "delegatecall", Severity::Medium, "CWE-829"),
            (
                "tx.origin",
                "tx.origin for auth",
                Severity::Medium,
                "CWE-287",
            ),
            (".call{", "low-level call", Severity::Low, "CWE-676"),
            (
                "block.timestamp",
                "block.timestamp",
                Severity::Low,
                "CWE-682",
            ),
            ("ecrecover", "ecrecover", Severity::Low, "CWE-347"),
        ];

        for (line_num, line) in source.lines().enumerate() {
            for (pattern, name, severity, cwe) in &dangerous_patterns {
                if line.contains(pattern) {
                    findings.push(
                        Finding::new(
                            format!("Dangerous function: {}", name),
                            format!(
                                "Use of {} detected. Review for potential security issues.",
                                name
                            ),
                            *severity,
                            FindingSource::ReapVenom {
                                check: "dangerous-function".to_string(),
                            },
                            path.to_path_buf(),
                        )
                        .at_line(line_num + 1)
                        .with_snippet(line.trim().to_string())
                        .with_cwe(cwe.to_string())
                        .with_confidence(0.7),
                    );
                }
            }
        }

        findings
    }

    fn check_visibility_issues(&self, contracts: &[Contract], path: &Path) -> Vec<Finding> {
        let mut findings = Vec::new();

        for contract in contracts {
            for func in &contract.functions {
                // Check for payable functions that might not need to be
                if func.state_mutability == StateMutability::Payable
                    && func.visibility == Visibility::External
                    && !func.name.contains("receive")
                    && !func.name.contains("deposit")
                    && !func.name.contains("buy")
                {
                    findings.push(
                        Finding::new(
                            format!("Payable function: {}", func.name),
                            "External payable function detected. Ensure it's intentional.",
                            Severity::Informational,
                            FindingSource::ReapVenom {
                                check: "payable-check".to_string(),
                            },
                            path.to_path_buf(),
                        )
                        .at_line(func.line)
                        .with_confidence(0.5),
                    );
                }
            }
        }

        findings
    }
}

impl Default for ContractAnalyzer {
    fn default() -> Self {
        Self::new().expect("Failed to create analyzer")
    }
}
