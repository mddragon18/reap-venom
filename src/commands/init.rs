use colored::Colorize;
use directories::ProjectDirs;
use std::io::{BufRead, Write};

pub async fn run(api_key: Option<String>) -> anyhow::Result<()> {
    println!("{}", "Initializing reap-venom...".green().bold());
    println!();

    // Create config directory
    let config_path = if let Some(proj_dirs) = ProjectDirs::from("io", "reap-venom", "reap") {
        let config_dir = proj_dirs.config_dir();
        std::fs::create_dir_all(config_dir)?;
        config_dir.join("config.toml")
    } else {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        let config_dir = std::path::PathBuf::from(home).join(".config").join("reap");
        std::fs::create_dir_all(&config_dir)?;
        config_dir.join("config.toml")
    };

    // Show free provider options
    println!(
        "{}",
        "FREE LLM Providers (no credit card required):"
            .cyan()
            .bold()
    );
    println!();
    println!(
        "  {} - Fastest inference, 14,400 req/day free",
        "1. Groq".green()
    );
    println!("      Signup: https://console.groq.com");
    println!();
    println!("  {} - Google AI, 60 req/min free", "2. Gemini".green());
    println!("      Signup: https://aistudio.google.com/apikey");
    println!();
    println!("  {} - Very fast, free tier", "3. Cerebras".green());
    println!("      Signup: https://cloud.cerebras.ai");
    println!();
    println!("  {} - Free access to 405B model", "4. SambaNova".green());
    println!("      Signup: https://cloud.sambanova.ai");
    println!();
    println!("  {} - Free credits on signup", "5. Together".green());
    println!("      Signup: https://together.ai");
    println!();
    println!("  {} - Some free models available", "6. OpenRouter".green());
    println!("      Signup: https://openrouter.ai");
    println!();
    println!("  {} - Requires payment", "7. OpenAI".yellow());
    println!();
    println!(
        "  {} - GitHub login via 'reap auth' (Copilot fallback)",
        "8. GitHub Copilot".green()
    );
    println!();

    // Get provider selection
    let provider = if let Some(key) = &api_key {
        // If API key provided, try to detect provider
        detect_provider(key)
    } else {
        print!("{}", "Select provider (1-8) [1]: ".cyan());
        std::io::stdout().flush()?;
        let mut input = String::new();
        std::io::stdin().lock().read_line(&mut input)?;
        let input = input.trim();

        match input {
            "" | "1" => "groq",
            "2" => "gemini",
            "3" => "cerebras",
            "4" => "sambanova",
            "5" => "together",
            "6" => "openrouter",
            "7" => "openai",
            "8" => {
                // Redirect to reap auth for GitHub Copilot
                println!();
                println!(
                    "{}",
                    "  GitHub Copilot uses 'reap auth' for authentication.".cyan()
                );
                println!("  Run: {}", "reap auth".green().bold());
                println!();
                println!("  Then add to your config.toml:");
                println!("    {}", "[llm]".dimmed());
                println!("    {}", "fallback = \"copilot\"".cyan());
                println!();
                return Ok(());
            }
            _ => "groq",
        }
        .to_string()
    };

    let (env_var, default_model, signup_url) = get_provider_info(&provider);

    // Get API key
    let api_key = if let Some(key) = api_key {
        key
    } else {
        println!();
        println!("Get your API key from: {}", signup_url.cyan());
        print!("{}", format!("Enter your {} API key: ", provider).cyan());
        std::io::stdout().flush()?;
        let mut key = String::new();
        std::io::stdin().lock().read_line(&mut key)?;
        key.trim().to_string()
    };

    // Write config file
    let config_content = format!(
        r#"# reap-venom configuration
# Free providers: groq, gemini, cerebras, sambanova, together, openrouter

[llm]
provider = "{provider}"
# model = "{default_model}"  # Uncomment to override default
max_tokens = 4096
temperature = 0.1

[tools]
# Uncomment and set paths if tools are not in PATH
# slither_path = "/home/user/slither-venv/bin/slither"
# aderyn_path = "/path/to/aderyn"
# forge_path = "/path/to/forge"

[output]
format = "text"
colors = true
verbosity = 1
"#
    );

    std::fs::write(&config_path, config_content)?;

    // Print instructions
    println!();
    println!("{}", "Configuration saved!".green().bold());
    println!("Config file: {}", config_path.display().to_string().cyan());
    println!();
    println!(
        "{}",
        "Add this to your shell profile (~/.bashrc, ~/.zshrc):".yellow()
    );
    println!();
    println!("  export {}=\"{}\"", env_var, api_key);
    println!();
    println!("Or run this now:");
    println!();
    println!("  {}=\"{}\"", env_var, api_key);
    println!();
    println!("Then run: {}", "reap doctor".cyan());
    println!();

    // Optionally set it for this session
    print!(
        "{}",
        "Set environment variable now for this session? (Y/n): ".cyan()
    );
    std::io::stdout().flush()?;
    let mut confirm = String::new();
    std::io::stdin().lock().read_line(&mut confirm)?;

    if confirm.trim().to_lowercase() != "n" {
        // SAFETY: We're setting an env var in a single-threaded context during init
        unsafe { std::env::set_var(env_var, &api_key) };
        println!();
        println!("{} {} is set for this session", "Done!".green(), env_var);
        println!("You can now use: {}", "reap chat".cyan());
    }

    Ok(())
}

fn detect_provider(api_key: &str) -> String {
    if api_key.starts_with("sk-ant") {
        "anthropic".to_string()
    } else if api_key.starts_with("sk-") {
        "openai".to_string()
    } else {
        // Default to groq for any other format (including gsk_ prefix)
        "groq".to_string()
    }
}

fn get_provider_info(provider: &str) -> (&'static str, &'static str, &'static str) {
    match provider {
        "groq" => (
            "GROQ_API_KEY",
            "llama-3.3-70b-versatile",
            "https://console.groq.com",
        ),
        "gemini" | "google" => (
            "GEMINI_API_KEY",
            "gemini-2.0-flash",
            "https://aistudio.google.com/apikey",
        ),
        "cerebras" => (
            "CEREBRAS_API_KEY",
            "llama-3.3-70b",
            "https://cloud.cerebras.ai",
        ),
        "sambanova" => (
            "SAMBANOVA_API_KEY",
            "Meta-Llama-3.1-405B-Instruct",
            "https://cloud.sambanova.ai",
        ),
        "together" => (
            "TOGETHER_API_KEY",
            "meta-llama/Llama-3.3-70B-Instruct-Turbo",
            "https://together.ai",
        ),
        "openrouter" => (
            "OPENROUTER_API_KEY",
            "meta-llama/llama-3.3-70b-instruct:free",
            "https://openrouter.ai",
        ),
        "openai" => ("OPENAI_API_KEY", "gpt-4o", "https://platform.openai.com"),
        "anthropic" => (
            "ANTHROPIC_API_KEY",
            "claude-3-5-sonnet-20241022",
            "https://console.anthropic.com",
        ),
        _ => ("REAP_API_KEY", "default", ""),
    }
}
