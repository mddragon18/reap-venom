use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, Paragraph, Wrap},
    Frame,
};

use crate::app::{App, AppState, ChatRole};

/// Render the application
pub fn render(frame: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(3), // Header
            Constraint::Min(10),   // Main content
            Constraint::Length(3), // Status bar
        ])
        .split(frame.area());

    render_header(frame, app, chunks[0]);

    match app.state {
        AppState::Dashboard => render_dashboard(frame, app, chunks[1]),
        AppState::Issues => render_issues(frame, app, chunks[1]),
        AppState::IssueDetail => render_issue_detail(frame, app, chunks[1]),
        AppState::Findings => render_findings(frame, app, chunks[1]),
        AppState::FindingDetail => render_finding_detail(frame, app, chunks[1]),
        AppState::Chat => render_chat(frame, app, chunks[1]),
        AppState::Help => render_help(frame, chunks[1]),
        AppState::Scanning => render_scanning(frame, chunks[1]),
    }

    render_status_bar(frame, app, chunks[2]);
}

fn render_header(frame: &mut Frame, app: &App, area: Rect) {
    let title = vec![
        Span::styled(
            "reap",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ),
        Span::raw("-"),
        Span::styled(
            "venom",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(
            format!("[{}]", state_label(app.state)),
            Style::default().fg(Color::Yellow),
        ),
    ];

    let header = Paragraph::new(Line::from(title)).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Security Auditor"),
    );

    frame.render_widget(header, area);
}

fn render_dashboard(frame: &mut Frame, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    // Project info
    let project_info = if let Some(ref project) = app.project {
        vec![
            format!("Project: {}", project.name),
            format!("Type: {}", project.project_type),
            format!("Contracts: {}", project.contracts.len()),
            format!("Source dirs: {:?}", project.src_dirs),
        ]
    } else {
        vec![
            "No project loaded".to_string(),
            "Run: reap scan <path>".to_string(),
        ]
    };

    let project_widget = Paragraph::new(project_info.join("\n"))
        .block(Block::default().borders(Borders::ALL).title("Project"))
        .wrap(Wrap { trim: true });

    frame.render_widget(project_widget, chunks[0]);

    // Right panel: Issues summary (primary) + findings count
    let right_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(chunks[1]);

    // Issues summary
    let issue_lines = if app.issues.is_empty() {
        vec![Line::from(Span::styled(
            "No issues yet. Run: reap scan <path>",
            Style::default().fg(Color::DarkGray),
        ))]
    } else {
        let mut lines = Vec::new();
        let (crit, high, med, low, info) = count_issue_severities(&app.issues);
        lines.push(Line::from(vec![
            Span::styled("Critical: ", Style::default().fg(Color::Red)),
            Span::raw(crit.to_string()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("High:     ", Style::default().fg(Color::LightRed)),
            Span::raw(high.to_string()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Medium:   ", Style::default().fg(Color::Yellow)),
            Span::raw(med.to_string()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Low:      ", Style::default().fg(Color::Blue)),
            Span::raw(low.to_string()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Info:     ", Style::default().fg(Color::Cyan)),
            Span::raw(info.to_string()),
        ]));
        // Status breakdown
        let confirmed = app
            .issues
            .iter()
            .filter(|i| i.status == reap_store::IssueStatus::Confirmed)
            .count();
        let fp = app
            .issues
            .iter()
            .filter(|i| i.status == reap_store::IssueStatus::LikelyFp)
            .count();
        let open = app
            .issues
            .iter()
            .filter(|i| i.status == reap_store::IssueStatus::Open)
            .count();
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("Confirmed: ", Style::default().fg(Color::Green)),
            Span::raw(confirmed.to_string()),
            Span::raw("  "),
            Span::styled("FP: ", Style::default().fg(Color::DarkGray)),
            Span::raw(fp.to_string()),
            Span::raw("  "),
            Span::styled("Open: ", Style::default().fg(Color::White)),
            Span::raw(open.to_string()),
        ]));
        lines
    };

    let issues_widget = Paragraph::new(issue_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Issues (i to view)"),
    );
    frame.render_widget(issues_widget, right_chunks[0]);

    // Raw findings count
    let (critical, high, medium, low, info) = count_finding_severities(&app.findings);
    let finding_lines = vec![
        Line::from(format!("Raw findings: {} total", app.findings.len())),
        Line::from(vec![
            Span::styled("C:", Style::default().fg(Color::Red)),
            Span::raw(format!("{} ", critical)),
            Span::styled("H:", Style::default().fg(Color::LightRed)),
            Span::raw(format!("{} ", high)),
            Span::styled("M:", Style::default().fg(Color::Yellow)),
            Span::raw(format!("{} ", medium)),
            Span::styled("L:", Style::default().fg(Color::Blue)),
            Span::raw(format!("{} ", low)),
            Span::styled("I:", Style::default().fg(Color::Cyan)),
            Span::raw(info.to_string()),
        ]),
    ];

    let findings_widget = Paragraph::new(finding_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Findings (f to view)"),
    );
    frame.render_widget(findings_widget, right_chunks[1]);
}

fn render_issues(frame: &mut Frame, app: &App, area: Rect) {
    if app.issues.is_empty() {
        let empty = Paragraph::new("No issues found. Run 'reap scan <path>' first.")
            .block(Block::default().borders(Borders::ALL).title("Issues"));
        frame.render_widget(empty, area);
        return;
    }

    let items: Vec<ListItem> = app
        .issues
        .iter()
        .enumerate()
        .map(|(i, issue)| {
            let severity_color = severity_color(issue.severity);
            let status_str = status_symbol(issue.status);

            let style = if i == app.selected_issue {
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };

            let loc = issue
                .primary_location
                .as_ref()
                .map(|l| format!("{}:{}", l.file.display(), l.line))
                .unwrap_or_else(|| "?".to_string());

            let conf_pct = (issue.confidence * 100.0) as u8;

            let line = Line::from(vec![
                Span::styled(
                    format!("{} ", status_str),
                    Style::default().fg(status_color(issue.status)),
                ),
                Span::styled(
                    format!("[{}] ", issue.severity.as_str()),
                    Style::default().fg(severity_color),
                ),
                Span::styled(&issue.title, style),
                Span::styled(
                    format!("  ({}%, {})", conf_pct, loc),
                    Style::default().fg(Color::DarkGray),
                ),
            ]);

            ListItem::new(line)
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Issues (j/k nav, Enter detail, t toggle status, Esc back)"),
    );

    frame.render_widget(list, area);
}

fn render_issue_detail(frame: &mut Frame, app: &App, area: Rect) {
    let Some(issue) = app.selected_issue() else {
        return;
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(area);

    // Top: issue details
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                "Severity:   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                issue.severity.as_str(),
                Style::default().fg(severity_color(issue.severity)),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "Status:     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                issue.status.as_str(),
                Style::default().fg(status_color(issue.status)),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "Confidence: ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("{:.0}%", issue.confidence * 100.0)),
        ]),
    ];

    if let Some(ref loc) = issue.primary_location {
        lines.push(Line::from(vec![
            Span::styled(
                "Location:   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("{}:{}", loc.file.display(), loc.line)),
        ]));
    }

    if let Some(ref cwe) = issue.cwe {
        lines.push(Line::from(vec![
            Span::styled(
                "CWE:        ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(cwe.clone()),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Description:",
        Style::default().add_modifier(Modifier::BOLD),
    )));
    // Word-wrap description into lines
    for desc_line in issue.description.lines() {
        lines.push(Line::from(desc_line.to_string()));
    }

    if !issue.recommendations.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Recommendations:",
            Style::default().add_modifier(Modifier::BOLD),
        )));
        for rec in &issue.recommendations {
            lines.push(Line::from(format!("  - {}", rec)));
        }
    }

    if !issue.tags.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("Tags: ", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(issue.tags.join(", "), Style::default().fg(Color::DarkGray)),
        ]));
    }

    let detail = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(issue.title.clone()),
        )
        .wrap(Wrap { trim: true });

    frame.render_widget(detail, chunks[0]);

    // Bottom: evidence
    let mut evidence_lines = Vec::new();
    if issue.evidence.is_empty() {
        evidence_lines.push(Line::from(Span::styled(
            "No evidence attached",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for (i, ev) in issue.evidence.iter().enumerate() {
            let kind = ev.kind.as_str();
            let desc = ev.description.as_deref().unwrap_or("(no description)");
            evidence_lines.push(Line::from(vec![
                Span::styled(format!("  {}. ", i + 1), Style::default().fg(Color::Yellow)),
                Span::styled(format!("[{}] ", kind), Style::default().fg(Color::Cyan)),
                Span::raw(desc.to_string()),
            ]));
        }
    }

    let evidence_widget = Paragraph::new(evidence_lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!("Evidence ({})", issue.evidence.len())),
        )
        .wrap(Wrap { trim: true });

    frame.render_widget(evidence_widget, chunks[1]);
}

fn render_findings(frame: &mut Frame, app: &App, area: Rect) {
    let items: Vec<ListItem> = app
        .findings
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let severity_color = severity_color(f.severity);

            let style = if i == app.selected_finding {
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };

            let line = Line::from(vec![
                Span::styled(
                    format!("[{}] ", f.severity.as_str()),
                    Style::default().fg(severity_color),
                ),
                Span::styled(&f.title, style),
                Span::raw(format!(" ({})", f.file.display())),
            ]);

            ListItem::new(line)
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Raw Findings (j/k nav, Enter detail, Esc back)"),
    );

    frame.render_widget(list, area);
}

fn render_finding_detail(frame: &mut Frame, app: &App, area: Rect) {
    if let Some(finding) = app.selected_finding() {
        let content = vec![
            Line::from(vec![
                Span::styled("Severity: ", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(finding.severity.to_string()),
            ]),
            Line::from(vec![
                Span::styled("Source: ", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(finding.source.to_string()),
            ]),
            Line::from(vec![
                Span::styled("File: ", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(format!(
                    "{}:{}",
                    finding.file.display(),
                    finding.line.unwrap_or(0)
                )),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                "Description:",
                Style::default().add_modifier(Modifier::BOLD),
            )),
            Line::from(finding.description.clone()),
            Line::from(""),
        ];

        let mut lines = content;

        if let Some(ref snippet) = finding.snippet {
            lines.push(Line::from(Span::styled(
                "Code:",
                Style::default().add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(snippet.clone()));
            lines.push(Line::from(""));
        }

        if let Some(ref suggestion) = finding.suggestion {
            lines.push(Line::from(Span::styled(
                "Suggestion:",
                Style::default().add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(suggestion.clone()));
        }

        let detail = Paragraph::new(lines)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(finding.title.clone()),
            )
            .wrap(Wrap { trim: true });

        frame.render_widget(detail, area);
    }
}

fn render_chat(frame: &mut Frame, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(5), Constraint::Length(3)])
        .split(area);

    // Chat messages
    let messages: Vec<Line> = app
        .chat_messages
        .iter()
        .map(|msg| {
            let (prefix, color) = match msg.role {
                ChatRole::User => ("You: ", Color::Cyan),
                ChatRole::Assistant => ("AI: ", Color::Green),
                ChatRole::System => (">>> ", Color::Yellow),
            };

            Line::from(vec![
                Span::styled(
                    prefix,
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::raw(&msg.content),
            ])
        })
        .collect();

    let messages_widget = Paragraph::new(messages)
        .block(Block::default().borders(Borders::ALL).title("Chat"))
        .wrap(Wrap { trim: true });

    frame.render_widget(messages_widget, chunks[0]);

    // Input
    let input = Paragraph::new(app.chat_input.clone()).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Input (Enter to send, Esc to go back)"),
    );

    frame.render_widget(input, chunks[1]);
}

fn render_help(frame: &mut Frame, area: Rect) {
    let help_text = vec![
        "Keyboard Shortcuts:",
        "",
        "  d - Dashboard",
        "  i - Issues list (triaged)",
        "  f - Raw findings list",
        "  c - Chat with AI",
        "  ? - This help",
        "  q - Quit",
        "",
        "In Issues/Findings:",
        "  j/k  - Navigate up/down",
        "  Enter - View detail",
        "  Esc   - Go back",
        "",
        "In Issue Detail:",
        "  t - Toggle status (open > confirmed > likely_fp > ...)",
        "",
        "Press any key to close help",
    ];

    let help = Paragraph::new(help_text.join("\n"))
        .block(Block::default().borders(Borders::ALL).title("Help"));

    frame.render_widget(help, area);
}

fn render_scanning(frame: &mut Frame, area: Rect) {
    let scanning = Paragraph::new("Scanning in progress...")
        .block(Block::default().borders(Borders::ALL).title("Scanning"));

    frame.render_widget(scanning, area);
}

fn render_status_bar(frame: &mut Frame, app: &App, area: Rect) {
    let status = Paragraph::new(app.status.clone()).block(Block::default().borders(Borders::ALL));

    frame.render_widget(status, area);
}

fn state_label(state: AppState) -> &'static str {
    match state {
        AppState::Dashboard => "Dashboard",
        AppState::Issues => "Issues",
        AppState::IssueDetail => "Issue Detail",
        AppState::Findings => "Findings",
        AppState::FindingDetail => "Finding Detail",
        AppState::Chat => "Chat",
        AppState::Scanning => "Scanning",
        AppState::Help => "Help",
    }
}

fn severity_color(severity: reap_core::Severity) -> Color {
    match severity {
        reap_core::Severity::Critical => Color::Red,
        reap_core::Severity::High => Color::LightRed,
        reap_core::Severity::Medium => Color::Yellow,
        reap_core::Severity::Low => Color::Blue,
        reap_core::Severity::Informational => Color::Cyan,
        reap_core::Severity::Gas => Color::Green,
    }
}

fn status_color(status: reap_store::IssueStatus) -> Color {
    match status {
        reap_store::IssueStatus::Open => Color::White,
        reap_store::IssueStatus::Confirmed => Color::Green,
        reap_store::IssueStatus::LikelyFp => Color::DarkGray,
        reap_store::IssueStatus::Fixed => Color::Cyan,
        reap_store::IssueStatus::WontFix => Color::DarkGray,
        reap_store::IssueStatus::NeedsReview => Color::Yellow,
    }
}

fn status_symbol(status: reap_store::IssueStatus) -> &'static str {
    match status {
        reap_store::IssueStatus::Open => "[ ]",
        reap_store::IssueStatus::Confirmed => "[!]",
        reap_store::IssueStatus::LikelyFp => "[~]",
        reap_store::IssueStatus::Fixed => "[x]",
        reap_store::IssueStatus::WontFix => "[-]",
        reap_store::IssueStatus::NeedsReview => "[?]",
    }
}

fn count_issue_severities(issues: &[reap_store::Issue]) -> (usize, usize, usize, usize, usize) {
    let mut critical = 0;
    let mut high = 0;
    let mut medium = 0;
    let mut low = 0;
    let mut info = 0;

    for issue in issues {
        match issue.severity {
            reap_core::Severity::Critical => critical += 1,
            reap_core::Severity::High => high += 1,
            reap_core::Severity::Medium => medium += 1,
            reap_core::Severity::Low => low += 1,
            reap_core::Severity::Informational | reap_core::Severity::Gas => info += 1,
        }
    }

    (critical, high, medium, low, info)
}

fn count_finding_severities(
    findings: &[reap_core::Finding],
) -> (usize, usize, usize, usize, usize) {
    let mut critical = 0;
    let mut high = 0;
    let mut medium = 0;
    let mut low = 0;
    let mut info = 0;

    for f in findings {
        match f.severity {
            reap_core::Severity::Critical => critical += 1,
            reap_core::Severity::High => high += 1,
            reap_core::Severity::Medium => medium += 1,
            reap_core::Severity::Low => low += 1,
            reap_core::Severity::Informational | reap_core::Severity::Gas => info += 1,
        }
    }

    (critical, high, medium, low, info)
}
