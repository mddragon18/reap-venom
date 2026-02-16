use std::path::PathBuf;
use clap::{Parser, Subcommand};

mod commands;

/// reap-venom: AI-powered security scanner for Solidity
#[derive(Parser)]
#[command(name = "reap")]
#[command(author, version, about, long_about = None)]
#[command(propagate_version = true)]
pub struct Cli {
    /// Configuration file path
    #[arg(short, long, global = true)]
    pub config: Option<PathBuf>,
    
    /// Enable verbose output
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,
    
    /// Output format (text, json, markdown)
    #[arg(short, long, global = true, default_value = "text")]
    pub format: String,
    
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Initialize reap-venom configuration
    Init {
        /// Set API key
        #[arg(long)]
        api_key: Option<String>,
    },
    
    /// Scan a project for vulnerabilities
    Scan {
        /// Path to project (defaults to current directory)
        #[arg(default_value = ".")]
        path: PathBuf,
        
        /// Run specific tools only
        #[arg(short, long)]
        tools: Option<Vec<String>>,
        
        /// Skip AI analysis
        #[arg(long)]
        no_ai: bool,
        
        /// Generate report after scan
        #[arg(short, long)]
        report: bool,
        
        /// Pipeline mode: fast, standard, deep
        #[arg(short, long, default_value = "fast")]
        mode: String,
        
        /// Resume a previous run by ID
        #[arg(long, visible_alias = "run-id")]
        resume: Option<String>,
        
        /// Force re-run all stages (don't skip completed)
        #[arg(long)]
        force: bool,
        
        /// Number of top issues to verify in deep mode
        #[arg(long, default_value = "3")]
        top: usize,
    },
    
    /// Interactive chat with AI about the codebase
    Chat {
        /// Path to project
        #[arg(default_value = ".")]
        path: PathBuf,
        
        /// Initial question/prompt
        #[arg(short, long)]
        question: Option<String>,
    },
    
    /// Analyze a specific file
    Analyze {
        /// File to analyze
        file: PathBuf,
        
        /// Include AI explanation
        #[arg(short, long)]
        explain: bool,
    },
    
    /// Generate a PoC exploit for a finding
    Poc {
        /// Finding ID or title
        finding: String,
        
        /// Output file for the PoC
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    
    /// Generate a security report
    Report {
        /// Path to project
        #[arg(default_value = ".")]
        path: PathBuf,
        
        /// Report format (markdown, pdf, html)
        #[arg(short, long, default_value = "markdown")]
        format: String,
        
        /// Output file
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    
    /// Launch interactive TUI
    Tui {
        /// Path to project
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    
    /// Check tool availability
    Doctor,
    
    /// Authenticate with LLM providers (API keys, GitHub Copilot)
    Auth,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    
    // Initialize logging
    let log_level = match cli.verbose {
        0 => "warn",
        1 => "info",
        2 => "debug",
        _ => "trace",
    };
    
    tracing_subscriber::fmt()
        .with_env_filter(format!("reap={}", log_level))
        .init();
    
    // Load configuration
    let config = reap_core::Config::load()?;
    
    // Execute command
    match cli.command {
        Commands::Init { api_key } => commands::init::run(api_key).await,
        Commands::Scan { path, tools, no_ai, report, mode, resume, force, top } => {
            commands::scan::run(path, tools, no_ai, report, mode, resume, force, top, cli.format, config).await
        }
        Commands::Chat { path, question } => {
            commands::chat::run(path, question, config).await
        }
        Commands::Analyze { file, explain } => {
            commands::analyze::run(file, explain, config).await
        }
        Commands::Poc { finding, output } => {
            commands::poc::run(finding, output, config).await
        }
        Commands::Report { path, format, output } => {
            commands::report::run(path, format, output, config).await
        }
        Commands::Tui { path } => {
            commands::tui::run(path, config).await
        }
        Commands::Doctor => commands::doctor::run().await,
        Commands::Auth => commands::auth::run().await,
    }
}
