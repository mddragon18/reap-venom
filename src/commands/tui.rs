use std::path::PathBuf;
use std::io;
use crossterm::{
    event::{self, Event},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};
use reap_core::{Config, Project};
use reap_store::RunStore;
use reap_tui::{App, handle_input, render};

pub async fn run(path: PathBuf, config: Config) -> anyhow::Result<()> {
    let path = std::fs::canonicalize(&path)?;
    
    // Setup terminal
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    
    // Create app
    let mut app = App::new(config);
    
    // Load project
    if let Ok(project) = Project::detect(&path) {
        app.set_project(project);
    }
    
    // Load issues and findings from the store (latest run)
    let store = RunStore::new(&path);
    if let Ok(Some(run_id)) = store.latest_run_id() {
        if let Ok(issues) = store.load_issues(run_id) {
            if !issues.is_empty() {
                app.add_issues(issues);
                // Start on the Issues view if we have triaged issues
                app.state = reap_tui::AppState::Issues;
            }
        }
        if let Ok(findings) = store.load_findings(run_id) {
            if !findings.is_empty() {
                app.add_findings(findings);
            }
        }
    }
    
    // Main loop
    let result = run_app(&mut terminal, &mut app).await;
    
    // Restore terminal
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    
    result
}

async fn run_app<B: ratatui::backend::Backend>(
    terminal: &mut Terminal<B>,
    app: &mut App,
) -> anyhow::Result<()> 
where 
    B::Error: Send + Sync + 'static,
{
    loop {
        terminal.draw(|f| render(f, app))?;
        
        if event::poll(std::time::Duration::from_millis(100))? {
            if let Event::Key(key) = event::read()? {
                handle_input(app, key);
            }
        }
        
        if app.should_quit {
            break;
        }
    }
    
    Ok(())
}
