use zellij_tile::prelude::*;

use crate::state::PluginMode;
use crate::ZmuxPlugin;

impl ZmuxPlugin {
    pub fn handle_key(&mut self, key: KeyWithModifier) -> bool {
        match &self.mode {
            PluginMode::Normal => self.handle_normal_key(key),
            PluginMode::PromptInput { .. } => self.handle_prompt_key(key),
            PluginMode::ProjectPicker { .. } => self.handle_project_picker_key(key),
            PluginMode::Confirm { .. } => self.handle_confirm_key(key),
            PluginMode::Help => self.handle_help_key(key),
        }
    }

    fn handle_normal_key(&mut self, key: KeyWithModifier) -> bool {
        if !key.has_no_modifiers() {
            return false;
        }

        match key.bare_key {
            BareKey::Char('n') => {
                if self.session_mode.is_hub() {
                    if self.session_mode.projects().is_empty() {
                        self.discover_projects();
                    }
                    self.mode = PluginMode::ProjectPicker { selected: 0 };
                } else {
                    self.mode = PluginMode::PromptInput { project: None };
                    self.input_buffer.clear();
                }
                true
            }
            BareKey::Char('j') | BareKey::Down => {
                if !self.panes.is_empty() {
                    self.selected = (self.selected + 1) % self.panes.len();
                }
                true
            }
            BareKey::Char('k') | BareKey::Up => {
                if !self.panes.is_empty() {
                    self.selected = if self.selected == 0 {
                        self.panes.len() - 1
                    } else {
                        self.selected - 1
                    };
                }
                true
            }
            BareKey::Enter => {
                if let Some(pane) = self.panes.get(self.selected) {
                    if let Some(pane_id) = pane.zellij_pane_id {
                        focus_terminal_pane(pane_id, true);
                    }
                }
                false
            }
            BareKey::Char('x') => {
                if !self.panes.is_empty() {
                    self.mode = PluginMode::Confirm {
                        action: "Close".to_string(),
                        pane_idx: self.selected,
                    };
                }
                true
            }
            BareKey::Char('q') => {
                close_self();
                false
            }
            BareKey::Char('?') => {
                self.mode = PluginMode::Help;
                true
            }
            _ => false,
        }
    }

    fn handle_prompt_key(&mut self, key: KeyWithModifier) -> bool {
        match key.bare_key {
            BareKey::Enter if key.has_no_modifiers() => {
                let prompt = self.input_buffer.trim().to_string();
                if !prompt.is_empty() {
                    // Extract project from mode before switching away
                    let project = match std::mem::replace(&mut self.mode, PluginMode::Normal) {
                        PluginMode::PromptInput { project } => project,
                        other => {
                            self.mode = other;
                            None
                        }
                    };
                    self.launch_agent(prompt, project);
                } else {
                    self.mode = PluginMode::Normal;
                }
                self.input_buffer.clear();
                true
            }
            BareKey::Esc => {
                self.mode = PluginMode::Normal;
                self.input_buffer.clear();
                true
            }
            BareKey::Backspace if key.has_no_modifiers() => {
                self.input_buffer.pop();
                true
            }
            BareKey::Char(c) if key.has_no_modifiers() => {
                self.input_buffer.push(c);
                true
            }
            _ => false,
        }
    }

    fn handle_project_picker_key(&mut self, key: KeyWithModifier) -> bool {
        let count = self.session_mode.projects().len();

        let current_selected = match &self.mode {
            PluginMode::ProjectPicker { selected } => *selected,
            _ => 0,
        };

        match key.bare_key {
            BareKey::Char('j') | BareKey::Down if key.has_no_modifiers() => {
                if count > 0 {
                    self.mode = PluginMode::ProjectPicker {
                        selected: (current_selected + 1) % count,
                    };
                }
                true
            }
            BareKey::Char('k') | BareKey::Up if key.has_no_modifiers() => {
                if count > 0 {
                    self.mode = PluginMode::ProjectPicker {
                        selected: if current_selected == 0 {
                            count - 1
                        } else {
                            current_selected - 1
                        },
                    };
                }
                true
            }
            BareKey::Enter if key.has_no_modifiers() => {
                if count > 0 {
                    let project = self.session_mode.projects()[current_selected].clone();
                    self.mode = PluginMode::PromptInput {
                        project: Some(project),
                    };
                    self.input_buffer.clear();
                } else {
                    self.mode = PluginMode::Normal;
                }
                true
            }
            BareKey::Esc => {
                self.mode = PluginMode::Normal;
                true
            }
            _ => false,
        }
    }

    fn handle_confirm_key(&mut self, key: KeyWithModifier) -> bool {
        match key.bare_key {
            BareKey::Enter if key.has_no_modifiers() => {
                if let PluginMode::Confirm { pane_idx, .. } = &self.mode {
                    let idx = *pane_idx;
                    self.close_agent(idx);
                }
                self.mode = PluginMode::Normal;
                true
            }
            BareKey::Esc | BareKey::Char('n') => {
                self.mode = PluginMode::Normal;
                true
            }
            _ => false,
        }
    }

    fn handle_help_key(&mut self, key: KeyWithModifier) -> bool {
        match key.bare_key {
            BareKey::Esc | BareKey::Char('?') | BareKey::Char('q') => {
                self.mode = PluginMode::Normal;
                true
            }
            _ => false,
        }
    }
}
