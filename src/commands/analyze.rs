use std::path::PathBuf;
use colored::Colorize;
use reap_core::Config;
use reap_parser::ContractAnalyzer;
use reap_llm::{SecurityAgent, create_provider};

pub async fn run(
    file: PathBuf,
    explain: bool,
    config: Config,
) -> anyhow::Result<()> {
    let file = std::fs::canonicalize(&file)?;
    
    println!("{} {}", "Analyzing:".cyan().bold(), file.display());
    
    // Parse and analyze the file
    let mut analyzer = ContractAnalyzer::new()?;
    let result = analyzer.analyze_file(&file)?;
    
    // Print contract info
    println!("\n{}", "CONTRACTS:".bold());
    for contract in &result.contracts {
        println!("  {} {} ({} functions, {} LoC)", 
            format!("{:?}", contract.kind).cyan(),
            contract.name.bold(),
            contract.functions.len(),
            contract.loc
        );
        
        for func in &contract.functions {
            let vis = format!("{:?}", func.visibility).to_lowercase();
            let mut_str = format!("{:?}", func.state_mutability).to_lowercase();
            println!("    - {} ({}, {})", func.name, vis, mut_str);
        }
    }
    
    // Print findings
    println!("\n{}", "FINDINGS:".bold());
    if result.findings.is_empty() {
        println!("  {}", "No issues found by static analysis.".green());
    } else {
        for finding in &result.findings {
            let severity_colored = match finding.severity {
                reap_core::Severity::Critical => finding.severity.to_string().red().bold(),
                reap_core::Severity::High => finding.severity.to_string().red(),
                reap_core::Severity::Medium => finding.severity.to_string().yellow(),
                reap_core::Severity::Low => finding.severity.to_string().blue(),
                _ => finding.severity.to_string().cyan(),
            };
            
            println!("  [{}] {} (line {})", 
                severity_colored, 
                finding.title,
                finding.line.unwrap_or(0)
            );
        }
    }
    
    // AI explanation
    if explain && config.has_llm_key() && !result.findings.is_empty() {
        println!("\n{}", "AI ANALYSIS:".bold());
        
        let provider = create_provider(&config)?;
        let mut agent = SecurityAgent::new(provider);
        
        for finding in &result.findings {
            println!("\n{} {}", "Explaining:".cyan(), finding.title);
            match agent.explain_finding(finding).await {
                Ok(explanation) => {
                    println!("{}", explanation);
                }
                Err(e) => {
                    eprintln!("{} {}", "Error:".red(), e);
                }
            }
        }
    } else if explain && !config.has_llm_key() {
        println!("\n{}", "AI explanation requires an API key. Run 'reap init' to configure.".yellow());
    }
    
    Ok(())
}
