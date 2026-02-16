use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::app::{App, AppState};

/// Handle keyboard input
pub fn handle_input(app: &mut App, key: KeyEvent) {
    // Global shortcuts
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('c') | KeyCode::Char('q') => {
                app.quit();
                return;
            }
            _ => {}
        }
    }

    match app.state {
        AppState::Dashboard
        | AppState::Findings
        | AppState::FindingDetail
        | AppState::Issues
        | AppState::IssueDetail => {
            handle_navigation(app, key);
        }
        AppState::Chat => {
            handle_chat_input(app, key);
        }
        AppState::Help => {
            // Any key closes help
            app.state = AppState::Dashboard;
        }
        AppState::Scanning => {
            // No input during scanning
        }
    }
}

fn handle_navigation(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Char('q') => app.quit(),
        KeyCode::Char('?') => app.state = AppState::Help,
        KeyCode::Char('d') => app.state = AppState::Dashboard,
        KeyCode::Char('i') => app.state = AppState::Issues,
        KeyCode::Char('f') => app.state = AppState::Findings,
        KeyCode::Char('c') => app.state = AppState::Chat,

        // Navigation: j/k or arrow keys
        KeyCode::Char('j') | KeyCode::Down => match app.state {
            AppState::Findings => app.next_finding(),
            AppState::Issues => app.next_issue(),
            _ => {}
        },
        KeyCode::Char('k') | KeyCode::Up => match app.state {
            AppState::Findings => app.prev_finding(),
            AppState::Issues => app.prev_issue(),
            _ => {}
        },
        KeyCode::Enter => match app.state {
            AppState::Findings => app.state = AppState::FindingDetail,
            AppState::Issues => app.state = AppState::IssueDetail,
            _ => {}
        },

        // Toggle issue status
        KeyCode::Char('t') => {
            if matches!(app.state, AppState::Issues | AppState::IssueDetail) {
                app.toggle_issue_status();
            }
        }

        KeyCode::Esc => match app.state {
            AppState::FindingDetail => app.state = AppState::Findings,
            AppState::IssueDetail => app.state = AppState::Issues,
            _ => app.state = AppState::Dashboard,
        },

        _ => {}
    }
}

fn handle_chat_input(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.state = AppState::Dashboard;
        }
        KeyCode::Enter => {
            if !app.chat_input.is_empty() {
                let input = std::mem::take(&mut app.chat_input);
                app.add_chat_message(crate::app::ChatRole::User, input);
                // Note: actual LLM response would be handled asynchronously
                app.add_chat_message(
                    crate::app::ChatRole::System,
                    "Processing... (async response not implemented in TUI yet)".to_string(),
                );
            }
        }
        KeyCode::Backspace => {
            app.chat_input.pop();
        }
        KeyCode::Char(c) => {
            app.chat_input.push(c);
        }
        _ => {}
    }
}
