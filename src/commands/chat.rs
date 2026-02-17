use colored::Colorize;
use reap_core::{Config, Project};
use reap_llm::{
    ChatHistory, LLMProvider, Message, RepoTools, ToolCall, ToolCallResult, ToolDefinition,
    create_provider, repo_tool_definitions,
};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub async fn run(path: PathBuf, question: Option<String>, config: Config) -> anyhow::Result<()> {
    let path = std::fs::canonicalize(&path)?;

    if !config.has_llm_key() {
        eprintln!("{}", "Error: No API key configured.".red());
        eprintln!("Set GROQ_API_KEY or run 'reap init'");
        return Ok(());
    }

    println!("{}", "reap-venom AI Chat".green().bold());
    println!("Project: {}", path.display().to_string().cyan());

    // Quick project detection
    let project = Project::detect(&path)?;
    println!(
        "Type: {} | {} source dirs",
        project.project_type,
        project.src_dirs.len()
    );
    println!(
        "Type {} for help, {} to quit",
        "/help".cyan(),
        "/quit".cyan()
    );
    println!();

    let provider = create_provider(&config)?;
    let mut agent = TypedToolAgent::new(provider, path.clone());

    // If a question was provided, answer it and exit
    if let Some(q) = question {
        println!("{} {}", "You:".cyan().bold(), q);
        let response = agent.run(&q).await?;
        println!("\n{} {}", "AI:".green().bold(), response);
        return Ok(());
    }

    // Interactive loop
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();

    loop {
        print!("{} ", "You>".cyan().bold());
        stdout.flush()?;

        let mut input = String::new();
        stdin.lock().read_line(&mut input)?;
        let input = input.trim();

        if input.is_empty() {
            continue;
        }

        if input.starts_with('/') {
            match input {
                "/quit" | "/exit" | "/q" => break,
                "/help" | "/h" => {
                    print_help();
                    continue;
                }
                "/clear" => {
                    agent.reset();
                    println!("{}", "Cleared.".yellow());
                    continue;
                }
                "/tools" => {
                    print_tools();
                    continue;
                }
                _ => {
                    println!("{}", "Unknown command.".yellow());
                    continue;
                }
            }
        }

        print!("{} ", "AI>".green().bold());
        stdout.flush()?;

        match agent.run(input).await {
            Ok(response) => println!("{}", response),
            Err(e) => eprintln!("{} {}", "Error:".red(), e),
        }
        println!();
    }

    Ok(())
}

/// Agent with typed repository tools
struct TypedToolAgent {
    provider: Box<dyn LLMProvider>,
    history: ChatHistory,
    project_root: PathBuf,
    tools: RepoTools,
    tool_defs: Vec<ToolDefinition>,
}

impl TypedToolAgent {
    fn new(provider: Box<dyn LLMProvider>, project_root: PathBuf) -> Self {
        let system = Self::system_prompt(&project_root);
        let tools = RepoTools::new(&project_root);
        let tool_defs = repo_tool_definitions();

        Self {
            provider,
            history: ChatHistory::with_system(system),
            project_root,
            tools,
            tool_defs,
        }
    }

    fn system_prompt(root: &Path) -> String {
        format!(
            r#"You are reap-venom, an AI security auditor analyzing smart contracts.

Project: {}

## AVAILABLE TOOLS

You have access to the following tools to explore the repository:

1. **list_files** - Find files matching a glob pattern
   - Arguments: {{"glob": "*.sol"}} or {{"glob": "contracts/**/*.sol"}}
   
2. **read_slice** - Read file contents with optional line range
   - Arguments: {{"path": "contracts/Token.sol"}} or {{"path": "src/lib.sol", "start_line": 10, "end_line": 50}}
   
3. **grep** - Search for patterns in files  
   - Arguments: {{"pattern": "onlyOwner"}} or {{"pattern": "transfer", "include_globs": ["*.sol"]}}

## USAGE

To use a tool, respond with a JSON object containing tool_calls:

```json
{{
    "tool_calls": [
        {{"name": "list_files", "arguments": {{"glob": "*.sol"}}}}
    ]
}}
```

You can call multiple tools at once. After I execute the tools, I'll provide the results, and you can continue.

When you're ready to provide a final answer (no more tools needed), just respond with plain text.

## GUIDELINES

1. ALWAYS use tools to explore code - never guess file contents
2. Start with list_files to understand the project structure  
3. Use grep to find specific patterns or functions
4. Use read_slice to read relevant code sections
5. Be thorough but focused - read only what's needed
6. Cite specific file paths and line numbers in your analysis

## SECURITY ANALYSIS

When analyzing code, look for:
- Reentrancy vulnerabilities
- Access control issues
- Integer overflow/underflow
- Unchecked external calls
- Logic errors
- Gas optimization issues

Rate findings by severity: Critical, High, Medium, Low, Informational, Gas"#,
            root.display()
        )
    }

    async fn run(&mut self, input: &str) -> anyhow::Result<String> {
        self.history.add_user(input);

        // Multi-turn tool loop
        let mut iterations = 0;
        const MAX_ITERATIONS: usize = 15;

        loop {
            iterations += 1;
            if iterations > MAX_ITERATIONS {
                return Ok("Max tool iterations reached. Please refine your query.".to_string());
            }

            let tool_response = self
                .provider
                .complete_with_tools(&self.history, &self.tool_defs)
                .await?;

            if tool_response.has_tool_calls() {
                // Execute tool calls
                let results = self.execute_tool_calls(&tool_response.tool_calls);

                // Add assistant message to history (tool call request)
                let call_summary: Vec<String> = tool_response
                    .tool_calls
                    .iter()
                    .map(|tc| format!("{}({})", tc.name, tc.arguments))
                    .collect();
                self.history.add(Message::assistant(format!(
                    "[Calling tools: {}]",
                    call_summary.join(", ")
                )));

                // Format and add tool results
                let tool_output = self.format_tool_results(&results);
                self.history
                    .add(Message::user(format!("[Tool Results]\n{}", tool_output)));

                // Show tool activity to user
                for result in &results {
                    if let Some(error) = &result.error {
                        eprintln!(
                            "\n{} {} - {}",
                            "Tool Error:".red(),
                            result.name,
                            error.message
                        );
                    } else {
                        eprintln!("\n{} {}", "Tool:".dimmed(), result.name);
                    }
                }

                continue;
            }

            // No tools called, return final response
            let text = tool_response.content.unwrap_or_default();
            self.history.add(Message::assistant(text.clone()));
            return Ok(text);
        }
    }

    fn execute_tool_calls(&self, calls: &[ToolCall]) -> Vec<ToolCallResult> {
        self.tools.execute_all(calls)
    }

    fn format_tool_results(&self, results: &[ToolCallResult]) -> String {
        results
            .iter()
            .map(|r| {
                if let Some(error) = &r.error {
                    format!("[{} ERROR] {}", r.name, error.message)
                } else if let Some(result) = &r.result {
                    // Format the result nicely
                    match r.name.as_str() {
                        "list_files" => {
                            let output: &serde_json::Value = result;
                            let files_opt = output
                                .get("files")
                                .and_then(|f: &serde_json::Value| f.as_array());

                            let files = if let Some(files_array) = files_opt {
                                files_array
                                    .iter()
                                    .filter_map(|v: &serde_json::Value| v.as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            } else {
                                String::new()
                            };

                            let total = output
                                .get("total_found")
                                .and_then(|t: &serde_json::Value| t.as_u64())
                                .unwrap_or(0);
                            let truncated = output
                                .get("truncated")
                                .and_then(|t: &serde_json::Value| t.as_bool())
                                .unwrap_or(false);

                            let suffix = if truncated {
                                format!(
                                    "\n... and {} more files",
                                    total.saturating_sub(files.lines().count() as u64)
                                )
                            } else {
                                String::new()
                            };
                            format!("[list_files] Found {} files:\n{}{}", total, files, suffix)
                        }
                        "read_slice" => {
                            let output: &serde_json::Value = result;
                            let path = output
                                .get("path")
                                .and_then(|p: &serde_json::Value| p.as_str())
                                .unwrap_or("unknown");
                            let content = output
                                .get("content")
                                .and_then(|c: &serde_json::Value| c.as_str())
                                .unwrap_or("");
                            let start = output
                                .get("start_line")
                                .and_then(|l: &serde_json::Value| l.as_u64())
                                .unwrap_or(1);
                            let end = output
                                .get("end_line")
                                .and_then(|l: &serde_json::Value| l.as_u64())
                                .unwrap_or(0);
                            let truncated = output
                                .get("truncated")
                                .and_then(|t: &serde_json::Value| t.as_bool())
                                .unwrap_or(false);

                            let suffix = if truncated { "\n... (truncated)" } else { "" };
                            format!(
                                "[read_slice: {} lines {}-{}]\n```\n{}{}```",
                                path, start, end, content, suffix
                            )
                        }
                        "grep" => {
                            let output: &serde_json::Value = result;
                            let matches_opt = output
                                .get("matches")
                                .and_then(|m: &serde_json::Value| m.as_array());

                            let matches = if let Some(matches_array) = matches_opt {
                                matches_array
                                    .iter()
                                    .filter_map(|v: &serde_json::Value| {
                                        let file = v.get("file")?.as_str()?;
                                        let line = v.get("line")?.as_u64()?;
                                        let content = v.get("content")?.as_str()?;
                                        Some(format!("{}:{}: {}", file, line, content))
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            } else {
                                String::new()
                            };

                            let total = output
                                .get("total_matches")
                                .and_then(|t: &serde_json::Value| t.as_u64())
                                .unwrap_or(0);
                            let truncated = output
                                .get("truncated")
                                .and_then(|t: &serde_json::Value| t.as_bool())
                                .unwrap_or(false);

                            let suffix = if truncated {
                                format!(
                                    "\n... and {} more matches",
                                    total.saturating_sub(matches.lines().count() as u64)
                                )
                            } else {
                                String::new()
                            };
                            format!("[grep] {} matches:\n{}{}", total, matches, suffix)
                        }
                        _ => format!(
                            "[{}] {}",
                            r.name,
                            serde_json::to_string_pretty(result).unwrap_or_default()
                        ),
                    }
                } else {
                    format!("[{}] No result", r.name)
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn reset(&mut self) {
        self.history = ChatHistory::with_system(Self::system_prompt(&self.project_root));
    }
}

fn print_help() {
    println!();
    println!("{}", "Commands:".bold());
    println!("  /help, /h   - Show this help");
    println!("  /quit, /q   - Exit chat");
    println!("  /clear      - Clear conversation");
    println!("  /tools      - Show available tools");
    println!();
    println!("{}", "The AI uses structured tools to analyze code:".bold());
    println!("  list_files  - Find files by pattern");
    println!("  read_slice  - Read file contents");
    println!("  grep        - Search in files");
    println!();
    println!("{}", "Example prompts:".bold());
    println!("  - Audit the ERC20 contract for vulnerabilities");
    println!("  - Find all access control modifiers");
    println!("  - Check for reentrancy issues in the Vault contract");
    println!("  - Analyze the token transfer logic");
    println!();
}

fn print_tools() {
    println!();
    println!("{}", "Available Repository Tools:".bold());
    for def in repo_tool_definitions() {
        println!();
        println!("  {} - {}", def.name.cyan(), def.description);
        println!(
            "  Parameters: {}",
            serde_json::to_string(&def.parameters).unwrap_or_default()
        );
    }
    println!();
}
