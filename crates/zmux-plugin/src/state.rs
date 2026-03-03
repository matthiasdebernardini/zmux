use zmux_core::types::{AgentStatus, TrackedPane};

#[derive(Clone, Debug, PartialEq)]
pub enum SessionMode {
    Repo,
    Hub { projects: Vec<String> },
}

impl Default for SessionMode {
    fn default() -> Self {
        Self::Repo
    }
}

impl SessionMode {
    pub fn is_hub(&self) -> bool {
        matches!(self, Self::Hub { .. })
    }

    pub fn projects(&self) -> &[String] {
        match self {
            Self::Hub { projects } => projects,
            Self::Repo => &[],
        }
    }
}

#[derive(Clone, Debug)]
pub enum PluginMode {
    Normal,
    PromptInput { project: Option<String> },
    ProjectPicker { selected: usize },
    Confirm { action: String, pane_idx: usize },
    Help,
}

impl Default for PluginMode {
    fn default() -> Self {
        Self::Normal
    }
}

/// Minimal counter-based ID generator (no uuid dep needed in WASM)
pub struct IdGenerator {
    counter: u64,
}

impl IdGenerator {
    pub fn new() -> Self {
        Self { counter: 0 }
    }

    pub fn next(&mut self) -> String {
        self.counter += 1;
        format!("{:08x}", self.counter)
    }
}

/// Notification debouncer — tracks last notification time per pane
pub struct NotificationState {
    /// Map of pane_id -> (last status notified, last notification timestamp as elapsed secs from load)
    last_notified: std::collections::HashMap<String, (AgentStatus, f64)>,
    pub elapsed_since_load: f64,
}

impl NotificationState {
    pub fn new() -> Self {
        Self {
            last_notified: std::collections::HashMap::new(),
            elapsed_since_load: 0.0,
        }
    }

    /// Returns true if we should send a notification for this status change
    pub fn should_notify(&mut self, pane_id: &str, new_status: AgentStatus) -> bool {
        let debounce_secs = 10.0;

        if let Some((last_status, last_time)) = self.last_notified.get(pane_id) {
            if *last_status == new_status {
                return false;
            }
            if self.elapsed_since_load - last_time < debounce_secs {
                return false;
            }
        }

        // Only notify on meaningful transitions
        let should = matches!(
            new_status,
            AgentStatus::Idle
                | AgentStatus::WaitingForInput
                | AgentStatus::Error
                | AgentStatus::Dead
                | AgentStatus::Done
        );

        if should {
            self.last_notified
                .insert(pane_id.to_string(), (new_status, self.elapsed_since_load));
        }

        should
    }
}

/// Create a new TrackedPane from prompt and generated IDs
pub fn new_tracked_pane(id: String, prompt: String, slug: String, project: Option<String>) -> TrackedPane {
    TrackedPane {
        id,
        zellij_pane_id: None,
        prompt,
        slug,
        status: AgentStatus::Starting,
        activity: "creating worktree...".to_string(),
        elapsed_secs: 0,
        created_at: String::new(),
        project,
    }
}
