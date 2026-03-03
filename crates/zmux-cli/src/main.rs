use clap::{Parser, Subcommand};
use std::env;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

#[derive(Parser)]
#[command(name = "zmux", about = "Parallel Claude Code agents in Zellij with git worktree isolation")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Initialize .zmux/ directory structure
    Init,
}

enum LaunchMode {
    Repo(PathBuf),
    Hub(PathBuf),
}

impl LaunchMode {
    fn root(&self) -> &PathBuf {
        match self {
            Self::Repo(r) | Self::Hub(r) => r,
        }
    }

    fn is_hub(&self) -> bool {
        matches!(self, Self::Hub(_))
    }
}

fn detect_mode() -> LaunchMode {
    let mut dir = env::current_dir().expect("cannot determine cwd");
    let original = dir.clone();
    loop {
        if dir.join(".git").exists() {
            return LaunchMode::Repo(dir);
        }
        if !dir.pop() {
            return LaunchMode::Hub(original);
        }
    }
}

fn init(root: &PathBuf, is_hub: bool) {
    let zmux_dir = root.join(".zmux").join("panes");
    fs::create_dir_all(&zmux_dir).expect("failed to create .zmux/panes/");

    if !is_hub {
        // Worktree and gitignore setup only for repo mode
        let worktrees_dir = root.join(".worktrees");
        fs::create_dir_all(&worktrees_dir).expect("failed to create .worktrees/");

        let gitignore_path = root.join(".gitignore");
        let existing = fs::read_to_string(&gitignore_path).unwrap_or_default();

        let mut additions = Vec::new();
        if !existing.contains(".zmux/") {
            additions.push(".zmux/");
        }
        if !existing.contains(".worktrees/") {
            additions.push(".worktrees/");
        }

        if !additions.is_empty() {
            let mut content = existing;
            if !content.ends_with('\n') && !content.is_empty() {
                content.push('\n');
            }
            for entry in additions {
                content.push_str(entry);
                content.push('\n');
            }
            fs::write(&gitignore_path, content).expect("failed to update .gitignore");
        }
    }

    eprintln!("zmux initialized in {}", root.display());
}

fn generate_layout(plugin_wasm_path: &str, mode: &str) -> String {
    format!(
        r#"layout {{
    floating_panes {{
        pane {{
            plugin location="file:{plugin_wasm_path}" {{
                mode "{mode}"
            }}
            x 1
            y 1
            width 40
            height "50%"
        }}
    }}
    pane focus=true
}}
"#
    )
}

fn find_plugin_wasm() -> String {
    let home = match dirs::home_dir() {
        Some(h) => h,
        None => return "zmux-plugin.wasm".to_string(),
    };

    let plugin_dir = home.join(".config/zellij/plugins");
    for name in ["zmux-plugin.wasm", "zmux_plugin.wasm"] {
        let path = plugin_dir.join(name);
        if path.exists() {
            return path.to_string_lossy().to_string();
        }
    }

    // Default path even if not yet installed
    plugin_dir
        .join("zmux-plugin.wasm")
        .to_string_lossy()
        .to_string()
}

fn get_zellij_sessions() -> Vec<String> {
    let output = Command::new("zellij")
        .args(["list-sessions", "--no-formatting", "--short"])
        .output();
    match output {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|l| l.to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        _ => vec![], // exit code 1 = no sessions, or zellij not found
    }
}

fn launch_session(root: &PathBuf, is_hub: bool) {
    // init is idempotent (create_dir_all), always run to ensure consistency
    init(root, is_hub);

    let mode_str = if is_hub { "hub" } else { "repo" };
    let plugin_path = find_plugin_wasm();
    let layout_content = generate_layout(&plugin_path, mode_str);

    // Write temporary layout file
    let layout_file = root.join(".zmux").join("layout.kdl");
    fs::write(&layout_file, &layout_content).expect("failed to write layout file");

    // Derive session name from directory
    let dir_name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "zmux".to_string());
    let session_name = format!("zmux-{dir_name}");

    // Check if session already exists and show picker
    let sessions = get_zellij_sessions();
    if sessions.contains(&session_name) {
        let choices = &["Attach to existing session", "Kill and relaunch"];
        let selection = dialoguer::Select::new()
            .with_prompt(format!("Session \"{session_name}\" already exists"))
            .items(choices)
            .default(0)
            .interact()
            .expect("failed to show picker");

        match selection {
            0 => {
                let err = Command::new("zellij")
                    .args(["attach", &session_name])
                    .current_dir(root)
                    .exec();
                eprintln!("failed to attach: {err}");
                std::process::exit(1);
            }
            1 => {
                let _ = Command::new("zellij")
                    .args(["delete-session", "--force", &session_name])
                    .status();
            }
            _ => unreachable!(),
        }
    }

    eprintln!("launching zellij session: {session_name}");

    // exec replaces this process with zellij
    let err = Command::new("zellij")
        .args([
            "--new-session-with-layout",
            &layout_file.to_string_lossy(),
            "--session",
            &session_name,
        ])
        .current_dir(root)
        .exec();

    // exec only returns on error
    eprintln!("failed to launch zellij: {err}");
    std::process::exit(1);
}

fn main() {
    let cli = Cli::parse();
    let mode = detect_mode();

    match cli.command {
        Some(Commands::Init) => init(mode.root(), mode.is_hub()),
        None => {
            if mode.is_hub() {
                eprintln!(
                    "zmux: hub mode (no git repo detected, using {} as hub root)",
                    mode.root().display()
                );
            }
            launch_session(mode.root(), mode.is_hub());
        }
    }
}
