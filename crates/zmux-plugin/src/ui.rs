use zmux_core::types::TrackedPane;

use crate::state::{PluginMode, SessionMode};

/// Render the sidebar UI into a string buffer using print_text.
/// Returns lines to be rendered.
pub fn render_sidebar(
    panes: &[TrackedPane],
    selected: usize,
    mode: &PluginMode,
    input_buffer: &str,
    session_mode: &SessionMode,
    rows: usize,
    cols: usize,
) -> Vec<String> {
    let mut lines = Vec::new();

    // Header
    match session_mode {
        SessionMode::Repo => {
            lines.push(format!("─ zmux {}", "─".repeat(cols.saturating_sub(8))));
        }
        SessionMode::Hub { projects } => {
            let header = format!("─ zmux hub ({} projects) ", projects.len());
            lines.push(format!(
                "{}{}",
                header,
                "─".repeat(cols.saturating_sub(header.len()))
            ));
        }
    }
    lines.push(String::new());

    if panes.is_empty() {
        lines.push("  No agents running".to_string());
        lines.push(String::new());
        match session_mode {
            SessionMode::Hub { .. } => {
                lines.push("  Press 'n' to pick a project".to_string());
            }
            SessionMode::Repo => {
                lines.push("  Press 'n' to launch one".to_string());
            }
        }
    } else {
        // Agent list
        let is_hub = session_mode.is_hub();
        for (i, pane) in panes.iter().enumerate() {
            let marker = if i == selected { ">>" } else { "  " };
            let icon = pane.status.icon();
            let elapsed = format_elapsed(pane.elapsed_secs);

            let display_name = if is_hub {
                if let Some(ref proj) = pane.project {
                    format!("{}/{}", proj, pane.slug)
                } else {
                    pane.slug.clone()
                }
            } else {
                pane.slug.clone()
            };

            // Truncate display name to fit
            let max_slug_len = cols.saturating_sub(14);
            let name = if display_name.len() > max_slug_len {
                format!(
                    "{}…",
                    &display_name[..max_slug_len.saturating_sub(1)]
                )
            } else {
                display_name
            };

            lines.push(format!(
                "{marker} {icon} {name:width$} {elapsed}",
                width = max_slug_len
            ));
        }
    }

    // Fill remaining space
    let used = lines.len();
    let footer_lines = match mode {
        PluginMode::PromptInput { .. } => 3,
        PluginMode::Confirm { .. } => 3,
        PluginMode::ProjectPicker { .. } => {
            // project list + header + footer
            let count = session_mode.projects().len();
            count + 3
        }
        _ => 4,
    };
    let available = rows.saturating_sub(footer_lines);
    for _ in used..available {
        lines.push(String::new());
    }

    // Footer / mode-specific UI
    match mode {
        PluginMode::Normal => {
            lines.push(String::new());
            if session_mode.is_hub() {
                lines.push(" n:new (pick project)  x:close".to_string());
            } else {
                lines.push(" n:new  Enter:jump  x:close".to_string());
            }
            lines.push(" ?:help  q:quit".to_string());
            lines.push(" Focus this pane for keys".to_string());
        }
        PluginMode::PromptInput { .. } => {
            lines.push("─ New Agent ".to_string());
            lines.push(format!(" > {input_buffer}█"));
            lines.push(" Enter:submit  Esc:cancel".to_string());
        }
        PluginMode::ProjectPicker { selected } => {
            lines.push("─ Select Project ".to_string());
            let projects = session_mode.projects();
            if projects.is_empty() {
                lines.push("  Scanning...".to_string());
            } else {
                for (i, proj) in projects.iter().enumerate() {
                    let marker = if i == *selected { ">>" } else { "  " };
                    lines.push(format!("{marker} {proj}"));
                }
            }
            lines.push(String::new());
            lines.push(" Enter:select  Esc:cancel".to_string());
        }
        PluginMode::Confirm { action, pane_idx } => {
            let slug = panes
                .get(*pane_idx)
                .map(|p| p.slug.as_str())
                .unwrap_or("?");
            lines.push(format!(" {action} '{slug}'?"));
            lines.push(" Enter:confirm  Esc:cancel".to_string());
            lines.push(String::new());
        }
        PluginMode::Help => {
            lines.push("─ Help ".to_string());
            lines.push(" n     - New agent".to_string());
            lines.push(" Enter - Focus agent pane".to_string());
            lines.push(" x     - Close agent".to_string());
            lines.push(" j/↓   - Select next".to_string());
            lines.push(" k/↑   - Select previous".to_string());
            lines.push(" q     - Quit zmux".to_string());
            lines.push(" ?/Esc - Close help".to_string());
        }
    }

    lines
}

fn format_elapsed(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else {
        format!("{}h", secs / 3600)
    }
}
