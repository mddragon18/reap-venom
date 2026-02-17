//! `reap auth` — authenticate with LLM providers.
//!
//! Supports two flows:
//! 1. **API Key** — paste a key for any provider (Groq, OpenAI, etc.)
//! 2. **GitHub**  — OAuth device flow for Copilot fallback

use std::io::{BufRead, Write};

use colored::Colorize;
use reap_core::AuthStore;

pub async fn run() -> anyhow::Result<()> {
    println!();
    println!("{}", "  Authentication Setup".cyan().bold());
    println!("{}", "  ====================".cyan());
    println!();
    println!(
        "  {} — Paste an API key for any provider (Groq, OpenAI, etc.)",
        "1. API Key".green()
    );
    println!(
        "  {} — Login with GitHub (for Copilot fallback)",
        "2. GitHub".green()
    );
    println!("  {} — Show stored credentials", "3. Status".yellow());
    println!("  {} — Remove stored credentials", "4. Logout".red());
    println!();

    print!("{}", "  Select method (1-4): ".cyan());
    std::io::stdout().flush()?;
    let mut input = String::new();
    std::io::stdin().lock().read_line(&mut input)?;

    match input.trim() {
        "1" => api_key_flow().await,
        "2" => github_flow().await,
        "3" => status_flow(),
        "4" => logout_flow(),
        "" => {
            println!("  No selection made. Run 'reap auth' again.");
            Ok(())
        }
        _ => {
            println!("  No selection made. Run 'reap auth' again.");
            Ok(())
        }
    }
}

/// Flow 1: Paste an API key
async fn api_key_flow() -> anyhow::Result<()> {
    println!();
    println!("{}", "  Select provider:".cyan());
    println!("    {} (GROQ_API_KEY)", "1. Groq".green());
    println!("    {} (GEMINI_API_KEY)", "2. Gemini".green());
    println!("    {} (OPENAI_API_KEY)", "3. OpenAI".green());
    println!("    {} (CEREBRAS_API_KEY)", "4. Cerebras".green());
    println!("    {} (SAMBANOVA_API_KEY)", "5. SambaNova".green());
    println!("    {} (TOGETHER_API_KEY)", "6. Together".green());
    println!("    {} (OPENROUTER_API_KEY)", "7. OpenRouter".green());
    println!();

    print!("{}", "  Select provider (1-7): ".cyan());
    std::io::stdout().flush()?;
    let mut choice = String::new();
    std::io::stdin().lock().read_line(&mut choice)?;

    let provider = match choice.trim() {
        "1" => "groq",
        "2" => "gemini",
        "3" => "openai",
        "4" => "cerebras",
        "5" => "sambanova",
        "6" => "together",
        "7" => "openrouter",
        _ => {
            println!("  Invalid selection.");
            return Ok(());
        }
    };

    println!();
    print!("{}", format!("  Enter {} API key: ", provider).cyan());
    std::io::stdout().flush()?;
    let mut api_key = String::new();
    std::io::stdin().lock().read_line(&mut api_key)?;
    let api_key = api_key.trim();

    if api_key.is_empty() {
        println!("  No key entered. Aborting.");
        return Ok(());
    }

    // Auto-detect provider from key prefix if possible
    let detected = detect_provider_from_key(api_key);
    if let Some(detected) = &detected
        && *detected != provider
    {
        println!(
            "  {} Key prefix suggests '{}', but you selected '{}'.",
            "Note:".yellow(),
            detected,
            provider
        );
    }

    // Save to auth store
    let mut store = AuthStore::load();
    store.set_api_key(provider, api_key);
    store.save()?;

    println!();
    println!(
        "  {} Saved! Provider: {}",
        "Done!".green().bold(),
        provider.cyan()
    );
    println!(
        "  Stored in: {}",
        AuthStore::path().display().to_string().dimmed()
    );
    println!();

    Ok(())
}

/// Flow 2: GitHub OAuth device flow for Copilot
async fn github_flow() -> anyhow::Result<()> {
    // Run the device flow (prints instructions to stderr)
    let token = reap_llm::oauth_device_flow().await?;

    // Save to auth store
    let mut store = AuthStore::load();
    store.set_copilot_token(secrecy::ExposeSecret::expose_secret(&token));
    store.save()?;

    println!();
    println!(
        "  {} Token saved to {}",
        "Done!".green().bold(),
        AuthStore::path().display().to_string().dimmed()
    );
    println!();
    println!("  To enable Copilot as fallback, add to your config.toml:");
    println!("    {}", "[llm]".dimmed());
    println!("    {}", "fallback = \"copilot\"".cyan());
    println!();
    println!(
        "  Config file: {}",
        reap_core::Config::config_path()
            .display()
            .to_string()
            .dimmed()
    );
    println!();

    Ok(())
}

/// Flow 3: Show stored credentials
fn status_flow() -> anyhow::Result<()> {
    let store = AuthStore::load();
    let providers = store.providers();

    println!();
    if providers.is_empty() {
        println!("  {} No credentials stored.", "Status:".yellow());
        println!("  Run '{}' to add credentials.", "reap auth".cyan());
    } else {
        println!("  {} Stored credentials:", "Status:".green());
        println!();
        for provider in &providers {
            let entry = store.entries.get(provider).unwrap();
            let kind = if entry.oauth_token.is_some() {
                "OAuth token"
            } else if entry.api_key.is_some() {
                "API key"
            } else {
                "empty"
            };
            let created = entry.created_at.as_deref().unwrap_or("unknown");
            println!(
                "    {} — {} (stored {})",
                provider.green(),
                kind,
                created.dimmed()
            );
        }
    }

    println!();
    println!(
        "  Auth store: {}",
        AuthStore::path().display().to_string().dimmed()
    );
    println!();

    Ok(())
}

/// Flow 4: Remove stored credentials
fn logout_flow() -> anyhow::Result<()> {
    let mut store = AuthStore::load();
    let providers = store.providers();

    if providers.is_empty() {
        println!();
        println!("  No credentials stored.");
        return Ok(());
    }

    println!();
    println!("{}", "  Stored credentials:".cyan());
    for (i, provider) in providers.iter().enumerate() {
        println!("    {}. {}", i + 1, provider.green());
    }
    println!("    {}. {}", providers.len() + 1, "All".red());
    println!();

    print!("{}", "  Remove which? ".cyan());
    std::io::stdout().flush()?;
    let mut choice = String::new();
    std::io::stdin().lock().read_line(&mut choice)?;

    let idx: usize = match choice.trim().parse() {
        Ok(n) => n,
        Err(_) => {
            println!("  Invalid selection.");
            return Ok(());
        }
    };

    if idx == providers.len() + 1 {
        // Remove all
        for p in &providers {
            store.remove(p);
        }
        store.save()?;
        println!("  {} All credentials removed.", "Done!".green().bold());
    } else if idx >= 1 && idx <= providers.len() {
        let provider = &providers[idx - 1];
        store.remove(provider);
        store.save()?;
        println!(
            "  {} Removed credentials for '{}'.",
            "Done!".green().bold(),
            provider
        );
    } else {
        println!("  Invalid selection.");
    }

    println!();
    Ok(())
}

fn detect_provider_from_key(key: &str) -> Option<&'static str> {
    if key.starts_with("gsk_") {
        Some("groq")
    } else if key.starts_with("sk-ant") {
        Some("anthropic")
    } else if key.starts_with("sk-") {
        Some("openai")
    } else if key.starts_with("AI") {
        Some("gemini")
    } else {
        None
    }
}
