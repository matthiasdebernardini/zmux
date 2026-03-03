mod input;
mod state;
mod ui;

use std::collections::{BTreeMap, HashMap, HashSet};
use zellij_tile::prelude::*;
use zmux_core::slug::slugify;
use zmux_core::types::{AgentStatus, StatusFile, TrackedPane};

use crate::state::{new_tracked_pane, IdGenerator, NotificationState, PluginMode, SessionMode};
use crate::ui::render_sidebar;

pub struct ZmuxPlugin {
    panes: Vec<TrackedPane>,
    selected: usize,
    mode: PluginMode,
    input_buffer: String,
    id_gen: IdGenerator,
    /// Maps context_id -> pane uuid for routing RunCommandResult
    pending_worktrees: HashMap<String, String>,
    pending_status: HashMap<String, String>,
    pending_close: HashMap<String, String>,
    pending_branch_delete: HashMap<String, String>,
    notifications: NotificationState,
    session_mode: SessionMode,
    /// Projects whose .worktrees/ dir has already been created
    initialized_projects: HashSet<String>,
    /// The initial empty 70% pane from layout (right side)
    main_pane_id: Option<u32>,
    /// Set to true after the initial pane has been closed (prevents re-detection)
    main_pane_closed: bool,
}

impl Default for ZmuxPlugin {
    fn default() -> Self {
        Self {
            panes: Vec::new(),
            selected: 0,
            mode: PluginMode::Normal,
            input_buffer: String::new(),
            id_gen: IdGenerator::new(),
            pending_worktrees: HashMap::new(),
            pending_status: HashMap::new(),
            pending_close: HashMap::new(),
            pending_branch_delete: HashMap::new(),
            notifications: NotificationState::new(),
            session_mode: SessionMode::Repo,
            initialized_projects: HashSet::new(),
            main_pane_id: None,
            main_pane_closed: false,
        }
    }
}

register_plugin!(ZmuxPlugin);

impl ZellijPlugin for ZmuxPlugin {
    fn load(&mut self, config: BTreeMap<String, String>) {
        request_permission(&[
            PermissionType::ReadApplicationState,
            PermissionType::ChangeApplicationState,
            PermissionType::OpenTerminalsOrPlugins,
            PermissionType::RunCommands,
            PermissionType::WriteToStdin,
        ]);
        subscribe(&[
            EventType::Key,
            EventType::PaneUpdate,
            EventType::RunCommandResult,
            EventType::Timer,
            EventType::CommandPaneOpened,
        ]);

        let mode_str = config.get("mode").map(|s| s.as_str()).unwrap_or("repo");
        if mode_str == "hub" {
            self.session_mode = SessionMode::Hub { projects: vec![] };
            self.discover_projects();
        }

        // Start polling timer
        set_timeout(3.0);
    }

    fn update(&mut self, event: Event) -> bool {
        match event {
            Event::Key(key) => self.handle_key(key),

            Event::RunCommandResult(exit_code, stdout, stderr, context) => {
                self.handle_command_result(exit_code, stdout, stderr, context)
            }

            Event::Timer(elapsed) => {
                self.notifications.elapsed_since_load += elapsed;
                self.poll_status();
                set_timeout(3.0);
                true
            }

            Event::PaneUpdate(manifest) => {
                self.check_pane_liveness(&manifest);
                true
            }

            Event::CommandPaneOpened(pane_id, context) => {
                if let Some(uuid) = context.get("zmux_uuid") {
                    if let Some(pane) = self.panes.iter_mut().find(|p| p.id == *uuid) {
                        pane.zellij_pane_id = Some(pane_id);
                    }
                    // On first agent, close the initial empty pane
                    if let Some(main_id) = self.main_pane_id.take() {
                        close_terminal_pane(main_id);
                        self.main_pane_closed = true;
                    }
                }
                true
            }

            _ => false,
        }
    }

    fn render(&mut self, rows: usize, cols: usize) {
        let lines = render_sidebar(
            &self.panes,
            self.selected,
            &self.mode,
            &self.input_buffer,
            &self.session_mode,
            rows,
            cols,
        );
        for line in lines {
            println!("{line}");
        }
    }

    fn pipe(&mut self, _msg: PipeMessage) -> bool {
        false
    }
}

/// Build a BTreeMap context with zmux_op and zmux_ctx pre-populated.
fn zmux_context(op: &str, ctx: &str) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("zmux_op".to_string(), op.to_string());
    m.insert("zmux_ctx".to_string(), ctx.to_string());
    m
}

/// Run a command, optionally inside a project directory.
/// If project is Some, uses run_command_with_env_variables_and_cwd and adds
/// zmux_project to the context. Otherwise uses plain run_command.
fn run_in_project(
    args: &[&str],
    project: Option<&str>,
    mut context: BTreeMap<String, String>,
) {
    if let Some(proj) = project {
        context.insert("zmux_project".to_string(), proj.to_string());
        run_command_with_env_variables_and_cwd(
            args,
            BTreeMap::new(),
            std::path::PathBuf::from(proj),
            context,
        );
    } else {
        run_command(args, context);
    }
}

impl ZmuxPlugin {
    /// Launch a new agent with the given prompt
    pub fn launch_agent(&mut self, prompt: String, project: Option<String>) {
        let uuid = self.id_gen.next();
        let slug = slugify(&prompt, &uuid);

        let pane = new_tracked_pane(uuid.clone(), prompt, slug.clone(), project.clone());
        self.panes.push(pane);

        let context_id = format!("wt_create_{uuid}");
        self.pending_worktrees.insert(context_id.clone(), uuid);

        if let Some(ref proj) = project {
            self.ensure_project_init(proj);
        }

        let context = zmux_context("worktree_create", &context_id);
        let branch = format!("zmux/{slug}");
        let worktree_path = format!(".worktrees/{slug}");
        run_in_project(
            &["git", "worktree", "add", "-b", &branch, &worktree_path],
            project.as_deref(),
            context,
        );
    }

    /// Handle results from run_command
    fn handle_command_result(
        &mut self,
        exit_code: Option<i32>,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
        context: BTreeMap<String, String>,
    ) -> bool {
        let op = context.get("zmux_op").map(|s| s.as_str()).unwrap_or("");
        let ctx_id = context.get("zmux_ctx").cloned().unwrap_or_default();

        match op {
            "worktree_create" => {
                if let Some(uuid) = self.pending_worktrees.remove(&ctx_id) {
                    if exit_code == Some(0) {
                        self.open_wrapper_pane(&uuid);
                    } else {
                        let err = String::from_utf8_lossy(&stderr);
                        eprintln!("zmux: worktree creation failed: {err}");
                        self.panes.retain(|p| p.id != uuid);
                    }
                }
                true
            }

            "status_poll" => {
                if let Some(uuid) = self.pending_status.remove(&ctx_id) {
                    if exit_code == Some(0) {
                        let content = String::from_utf8_lossy(&stdout);
                        if let Ok(status_file) = serde_json::from_str::<StatusFile>(&content) {
                            self.update_pane_status(&uuid, &status_file);
                        }
                    }
                }
                true
            }

            "worktree_remove" => {
                if let Some(uuid) = self.pending_close.remove(&ctx_id) {
                    if exit_code == Some(0) {
                        if let Some(pane) = self.panes.iter().find(|p| p.id == uuid) {
                            let slug = pane.slug.clone();
                            let project = pane.project.clone();
                            let branch_ctx = format!("branch_del_{uuid}");
                            self.pending_branch_delete
                                .insert(branch_ctx.clone(), uuid.clone());

                            let context = zmux_context("branch_delete", &branch_ctx);
                            let branch = format!("zmux/{slug}");
                            run_in_project(
                                &["git", "branch", "-D", &branch],
                                project.as_deref(),
                                context,
                            );
                        }
                        self.panes.retain(|p| p.id != uuid);
                        if self.selected >= self.panes.len() && !self.panes.is_empty() {
                            self.selected = self.panes.len() - 1;
                        }
                    } else {
                        let err = String::from_utf8_lossy(&stderr);
                        eprintln!("zmux: worktree removal failed: {err}");
                    }
                }
                true
            }

            "branch_delete" | "notification" | "project_init" => {
                self.pending_branch_delete.remove(&ctx_id);
                true
            }

            "project_discover" => {
                if exit_code == Some(0) {
                    let output = String::from_utf8_lossy(&stdout);
                    let mut projects: Vec<String> = output
                        .lines()
                        .filter_map(|line| {
                            let trimmed = line.trim();
                            let path = trimmed.strip_prefix("./").unwrap_or(trimmed);
                            path.strip_suffix("/.git").map(|s| s.to_string())
                        })
                        .collect();
                    projects.sort();
                    if let SessionMode::Hub { projects: ref mut ps } = self.session_mode {
                        *ps = projects;
                    }
                }
                true
            }

            _ => false,
        }
    }

    /// Open a command pane running zmux-wrapper for the given agent
    fn open_wrapper_pane(&mut self, uuid: &str) {
        let pane = match self.panes.iter().find(|p| p.id == uuid) {
            Some(p) => p,
            None => return,
        };

        let slug = &pane.slug;
        let prompt = &pane.prompt;
        let project = &pane.project;

        let worktree_path = if let Some(proj) = project {
            format!("{proj}/.worktrees/{slug}")
        } else {
            format!(".worktrees/{slug}")
        };
        let status_dir = format!(".zmux/panes/{uuid}");

        let mut args = vec![
            "--id".to_string(),
            uuid.to_string(),
            "--prompt".to_string(),
            prompt.clone(),
            "--worktree".to_string(),
            worktree_path,
            "--status-dir".to_string(),
            status_dir,
        ];

        if let Some(proj) = project {
            args.push("--project".to_string());
            args.push(proj.clone());
        }

        let cmd = CommandToRun::new_with_args(
            "zmux-wrapper",
            args.iter().map(|s| s.as_str()).collect(),
        );

        let mut context = BTreeMap::new();
        context.insert("zmux_uuid".to_string(), uuid.to_string());

        // Focus the right-side area so the new pane splits there, not in the sidebar
        let focus_target = self
            .main_pane_id
            .or_else(|| self.panes.iter().rev().find_map(|p| p.zellij_pane_id));
        if let Some(target_id) = focus_target {
            focus_terminal_pane(target_id, false);
        }

        open_command_pane(cmd, context);
    }

    /// Poll status files for all active panes
    fn poll_status(&mut self) {
        for pane in &self.panes {
            if pane.status.is_terminal() {
                continue;
            }
            let uuid = &pane.id;
            let ctx_id = format!("status_{uuid}");

            if self.pending_status.contains_key(&ctx_id) {
                continue;
            }

            self.pending_status.insert(ctx_id.clone(), uuid.clone());

            let status_path = format!(".zmux/panes/{uuid}/status.json");
            let context = zmux_context("status_poll", &ctx_id);
            run_command(&["cat", &status_path], context);
        }
    }

    /// Update a pane's status from a StatusFile
    fn update_pane_status(&mut self, uuid: &str, status_file: &StatusFile) {
        let idx = match self.panes.iter().position(|p| p.id == uuid) {
            Some(i) => i,
            None => return,
        };

        let prev_status = self.panes[idx].status;
        let slug = self.panes[idx].slug.clone();

        self.panes[idx].status = status_file.status;
        self.panes[idx].activity = status_file.activity.clone();
        self.panes[idx].elapsed_secs = status_file.elapsed_secs;

        if prev_status != status_file.status {
            self.send_notification_if_needed(uuid, status_file.status, &slug);
        }
    }

    /// Send macOS notification via osascript if appropriate
    fn send_notification_if_needed(
        &mut self,
        pane_id: &str,
        new: AgentStatus,
        slug: &str,
    ) {
        if !self.notifications.should_notify(pane_id, new) {
            return;
        }

        let message = match new {
            AgentStatus::Idle => format!("Agent finished: {slug}"),
            AgentStatus::WaitingForInput => format!("Agent needs input: {slug}"),
            AgentStatus::Error => format!("Agent error: {slug}"),
            AgentStatus::Dead => format!("Agent crashed: {slug}"),
            AgentStatus::Done => format!("Agent completed: {slug}"),
            _ => return,
        };

        let script = format!(
            "display notification \"{message}\" with title \"zmux\" sound name \"Glass\""
        );

        let mut context = BTreeMap::new();
        context.insert("zmux_op".to_string(), "notification".to_string());

        run_command(&["osascript", "-e", &script], context);
    }

    /// Close an agent pane and clean up its worktree
    pub fn close_agent(&mut self, idx: usize) {
        let pane = match self.panes.get(idx) {
            Some(p) => p,
            None => return,
        };

        let uuid = pane.id.clone();
        let slug = pane.slug.clone();
        let project = pane.project.clone();

        if let Some(pane_id) = pane.zellij_pane_id {
            close_terminal_pane(pane_id);
        }

        let ctx_id = format!("wt_remove_{uuid}");
        self.pending_close.insert(ctx_id.clone(), uuid);

        let context = zmux_context("worktree_remove", &ctx_id);
        let worktree_path = format!(".worktrees/{slug}");
        run_in_project(
            &["git", "worktree", "remove", "--force", &worktree_path],
            project.as_deref(),
            context,
        );
    }

    /// Discover git repos in subdirectories (hub mode)
    fn discover_projects(&self) {
        let context = zmux_context("project_discover", "discover");
        run_command(
            &["find", ".", "-maxdepth", "2", "-name", ".git", "-type", "d"],
            context,
        );
    }

    /// Ensure a project's .worktrees/ dir exists (hub mode, cached)
    fn ensure_project_init(&mut self, project: &str) {
        if self.initialized_projects.contains(project) {
            return;
        }
        self.initialized_projects.insert(project.to_string());

        let mut context = BTreeMap::new();
        context.insert("zmux_op".to_string(), "project_init".to_string());
        run_command_with_env_variables_and_cwd(
            &["mkdir", "-p", ".worktrees"],
            BTreeMap::new(),
            std::path::PathBuf::from(project),
            context,
        );
    }

    /// Check if tracked panes still exist in the Zellij pane manifest
    fn check_pane_liveness(&mut self, manifest: &PaneManifest) {
        // Detect the initial right-side pane (only before we've ever closed it)
        if self.main_pane_id.is_none() && !self.main_pane_closed {
            let ids = get_plugin_ids();
            for (_tab_idx, panes) in &manifest.panes {
                let has_our_plugin = panes.iter().any(|p| p.is_plugin && p.id == ids.plugin_id);
                if has_our_plugin {
                    let tracked_ids: HashSet<u32> =
                        self.panes.iter().filter_map(|p| p.zellij_pane_id).collect();
                    if let Some(main_pane) = panes.iter().find(|p| {
                        !p.is_plugin
                            && !p.is_floating
                            && !p.is_suppressed
                            && p.is_selectable
                            && !tracked_ids.contains(&p.id)
                    }) {
                        self.main_pane_id = Some(main_pane.id);
                    }
                    break;
                }
            }
        }

        // Validate main_pane_id still exists in the manifest
        if let Some(main_id) = self.main_pane_id {
            let exists = manifest
                .panes
                .values()
                .flat_map(|panes| panes.iter())
                .any(|p| p.id == main_id);
            if !exists {
                self.main_pane_id = None;
            }
        }

        // Check liveness of tracked agent panes
        let all_pane_ids: HashSet<u32> = manifest
            .panes
            .values()
            .flat_map(|panes| panes.iter().map(|p| p.id))
            .collect();

        for pane in &mut self.panes {
            if let Some(zellij_id) = pane.zellij_pane_id {
                if !all_pane_ids.contains(&zellij_id) && !pane.status.is_terminal() {
                    pane.status = AgentStatus::Dead;
                    pane.activity = "pane closed externally".to_string();
                }
            }
        }
    }
}
