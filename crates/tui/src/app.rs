use reap_core::{Config, Finding, Project};
use reap_store::{Issue, IssueStatus};

/// Main application state
pub struct App {
    /// Current state
    pub state: AppState,

    /// Loaded project
    pub project: Option<Project>,

    /// Security findings (raw, from tools)
    pub findings: Vec<Finding>,

    /// Triaged issues (from LLM triage/verify)
    pub issues: Vec<Issue>,

    /// Selected finding index
    pub selected_finding: usize,

    /// Selected issue index
    pub selected_issue: usize,

    /// Chat input buffer
    pub chat_input: String,

    /// Chat messages
    pub chat_messages: Vec<ChatMessage>,

    /// Status message
    pub status: String,

    /// Should quit
    pub should_quit: bool,

    /// Configuration
    pub config: Config,
}

/// Application states
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppState {
    /// Main dashboard
    Dashboard,
    /// Viewing findings list (raw tool output)
    Findings,
    /// Viewing a specific finding
    FindingDetail,
    /// Viewing triaged issues list
    Issues,
    /// Viewing a specific issue
    IssueDetail,
    /// Chat interface
    Chat,
    /// Scanning in progress
    Scanning,
    /// Help screen
    Help,
}

/// Chat message in the UI
#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
    System,
}

impl App {
    pub fn new(config: Config) -> Self {
        Self {
            state: AppState::Dashboard,
            project: None,
            findings: Vec::new(),
            issues: Vec::new(),
            selected_finding: 0,
            selected_issue: 0,
            chat_input: String::new(),
            chat_messages: vec![ChatMessage {
                role: ChatRole::System,
                content: "Welcome to reap-venom! Press ? for help.".to_string(),
            }],
            status: "Ready".to_string(),
            should_quit: false,
            config,
        }
    }

    pub fn set_project(&mut self, project: Project) {
        self.status = format!("Loaded: {} ({})", project.name, project.project_type);
        self.project = Some(project);
    }

    pub fn add_findings(&mut self, findings: Vec<Finding>) {
        self.findings.extend(findings);
        self.findings.sort_by(|a, b| a.severity.cmp(&b.severity));
        self.status = format!("{} findings loaded", self.findings.len());
    }

    pub fn add_issues(&mut self, issues: Vec<Issue>) {
        self.issues.extend(issues);
        // Sort by severity (Critical first), then by confidence (highest first)
        self.issues.sort_by(|a, b| {
            a.severity.cmp(&b.severity).then_with(|| {
                b.confidence
                    .partial_cmp(&a.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        });
        self.update_status();
    }

    fn update_status(&mut self) {
        let parts: Vec<String> = [
            if self.issues.is_empty() {
                None
            } else {
                Some(format!("{} issues", self.issues.len()))
            },
            if self.findings.is_empty() {
                None
            } else {
                Some(format!("{} findings", self.findings.len()))
            },
        ]
        .into_iter()
        .flatten()
        .collect();

        if !parts.is_empty() {
            self.status = parts.join(", ");
        }
    }

    pub fn selected_finding(&self) -> Option<&Finding> {
        self.findings.get(self.selected_finding)
    }

    pub fn selected_issue(&self) -> Option<&Issue> {
        self.issues.get(self.selected_issue)
    }

    pub fn next_finding(&mut self) {
        if !self.findings.is_empty() {
            self.selected_finding = (self.selected_finding + 1) % self.findings.len();
        }
    }

    pub fn prev_finding(&mut self) {
        if !self.findings.is_empty() {
            self.selected_finding = self
                .selected_finding
                .checked_sub(1)
                .unwrap_or(self.findings.len() - 1);
        }
    }

    pub fn next_issue(&mut self) {
        if !self.issues.is_empty() {
            self.selected_issue = (self.selected_issue + 1) % self.issues.len();
        }
    }

    pub fn prev_issue(&mut self) {
        if !self.issues.is_empty() {
            self.selected_issue = self
                .selected_issue
                .checked_sub(1)
                .unwrap_or(self.issues.len() - 1);
        }
    }

    /// Toggle issue status through the triage workflow
    pub fn toggle_issue_status(&mut self) {
        if let Some(issue) = self.issues.get_mut(self.selected_issue) {
            issue.set_status(match issue.status {
                IssueStatus::Open => IssueStatus::Confirmed,
                IssueStatus::Confirmed => IssueStatus::LikelyFp,
                IssueStatus::LikelyFp => IssueStatus::WontFix,
                IssueStatus::WontFix => IssueStatus::NeedsReview,
                IssueStatus::NeedsReview => IssueStatus::Open,
                IssueStatus::Fixed => IssueStatus::Open,
            });
        }
    }

    pub fn add_chat_message(&mut self, role: ChatRole, content: String) {
        self.chat_messages.push(ChatMessage { role, content });
    }

    pub fn quit(&mut self) {
        self.should_quit = true;
    }
}
