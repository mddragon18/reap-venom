use colored::Colorize;
use reap_tools::{ToolRunner, Slither, Aderyn};
use std::path::PathBuf;

pub async fn run() -> anyhow::Result<()> {
    println!("{}", "reap-venom Doctor".green().bold());
    println!("{}", "Checking your setup...".cyan());
    println!();
    
    let mut all_good = true;
    
    // Check API keys
    print!("LLM Provider: ");
    let (provider, env_var) = check_api_keys();
    if let Some(p) = provider {
        println!("{} ({})", p.green(), env_var.unwrap_or("").dimmed());
    } else {
        println!("{}", "not configured".red());
        println!("  Run: reap init");
        println!("  Free options: groq, gemini, cerebras, sambanova");
        all_good = false;
    }
    
    // Check Slither - try common locations
    print!("Slither: ");
    let slither_paths = get_slither_paths();
    let mut slither_found = false;
    
    for path in &slither_paths {
        let slither = Slither::with_path(path.clone());
        if slither.is_available().await {
            println!("{} ({})", "installed".green(), path.display());
            slither_found = true;
            break;
        }
    }
    
    if !slither_found {
        // Try default PATH
        let slither = Slither::new();
        if slither.is_available().await {
            println!("{}", "installed".green());
        } else {
            println!("{}", "not found".yellow());
            println!("  Install with: pip install slither-analyzer");
            println!("  Or set path in config: slither_path = \"/path/to/slither\"");
        }
    }
    
    // Check Aderyn
    print!("Aderyn: ");
    let aderyn = Aderyn::new();
    if aderyn.is_available().await {
        println!("{}", "installed".green());
    } else {
        println!("{}", "not found".yellow());
        println!("  Install with: cargo install aderyn");
    }
    
    // Check Foundry
    print!("Foundry: ");
    if which_exists("forge").await {
        println!("{}", "installed".green());
    } else {
        println!("{}", "not found".yellow());
        println!("  Install with: curl -L https://foundry.paradigm.xyz | bash");
    }
    
    // Config file
    print!("Config: ");
    let config_path = reap_core::Config::config_path();
    if config_path.exists() {
        println!("{} ({})", "found".green(), config_path.display());
    } else {
        println!("{}", "not found".yellow());
        println!("  Run: reap init");
    }
    
    println!();
    if all_good {
        println!("{}", "All systems go!".green().bold());
    } else {
        println!("{}", "Some issues found. See above for fixes.".yellow());
    }
    
    Ok(())
}

fn get_slither_paths() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home".to_string());
    vec![
        PathBuf::from(format!("{}/slither-venv/bin/slither", home)),
        PathBuf::from(format!("{}/.local/bin/slither", home)),
        PathBuf::from(format!("{}/venv/bin/slither", home)),
        PathBuf::from(format!("{}/.venv/bin/slither", home)),
        PathBuf::from("/usr/local/bin/slither"),
    ]
}

async fn which_exists(cmd: &str) -> bool {
    tokio::process::Command::new("which")
        .arg(cmd)
        .output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn check_api_keys() -> (Option<&'static str>, Option<&'static str>) {
    let providers = [
        ("GROQ_API_KEY", "groq"),
        ("GEMINI_API_KEY", "gemini"),
        ("CEREBRAS_API_KEY", "cerebras"),
        ("SAMBANOVA_API_KEY", "sambanova"),
        ("TOGETHER_API_KEY", "together"),
        ("OPENROUTER_API_KEY", "openrouter"),
        ("OPENAI_API_KEY", "openai"),
        ("ANTHROPIC_API_KEY", "anthropic"),
        ("REAP_API_KEY", "custom"),
    ];
    
    for (env_var, provider) in providers {
        if std::env::var(env_var).is_ok() {
            return (Some(provider), Some(env_var));
        }
    }
    
    (None, None)
}
