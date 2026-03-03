use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum AgentStatus {
    Starting,
    Working,
    Idle,
    WaitingForInput,
    Error,
    Done,
    Dead,
}

impl AgentStatus {
    pub fn icon(&self) -> &'static str {
        match self {
            Self::Starting => "◌",
            Self::Working => "⟳",
            Self::Idle => "●",
            Self::WaitingForInput => "◆",
            Self::Error => "✗",
            Self::Done => "✓",
            Self::Dead => "✗",
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Done | Self::Dead)
    }
}

/// Written by zmux-wrapper, read by zmux-plugin via run_command("cat")
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StatusFile {
    pub pane_id: String,
    pub status: AgentStatus,
    pub activity: String,
    pub prompt: String,
    pub slug: String,
    pub elapsed_secs: u64,
    pub updated_at: String,
    pub pid: u32,
    /// Which project this agent belongs to (None = repo mode, Some = hub mode)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

/// Plugin-side tracking of a managed agent pane
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TrackedPane {
    pub id: String,
    pub zellij_pane_id: Option<u32>,
    pub prompt: String,
    pub slug: String,
    pub status: AgentStatus,
    pub activity: String,
    pub elapsed_secs: u64,
    pub created_at: String,
    /// Which project this agent belongs to (None = repo mode, Some = hub mode)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}
