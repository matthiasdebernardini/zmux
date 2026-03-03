mod atomic_write;
mod status;

use clap::Parser;
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use signal_hook::consts::{SIGINT, SIGTERM, SIGWINCH};
use signal_hook_tokio::Signals;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tokio::io::AsyncReadExt;
use tokio::sync::Mutex;
use zmux_core::types::{AgentStatus, StatusFile};

use crate::atomic_write::atomic_write;
use crate::status::{detect_status, extract_activity, strip_ansi};

#[derive(Parser)]
#[command(name = "zmux-wrapper")]
struct Args {
    /// Unique pane ID (UUID)
    #[arg(long)]
    id: String,

    /// Task prompt to send to Claude (optional — omit for interactive mode)
    #[arg(long)]
    prompt: Option<String>,

    /// Path to the git worktree
    #[arg(long)]
    worktree: PathBuf,

    /// Directory for status files
    #[arg(long)]
    status_dir: PathBuf,

    /// Project name (hub mode only)
    #[arg(long)]
    project: Option<String>,
}

/// Shared output buffer for status detection
struct OutputBuffer {
    lines: VecDeque<String>,
    current_line: String,
}

impl OutputBuffer {
    fn new() -> Self {
        Self {
            lines: VecDeque::with_capacity(50),
            current_line: String::new(),
        }
    }

    fn push_data(&mut self, data: &str) {
        for c in data.chars() {
            if c == '\n' {
                let stripped = strip_ansi(&self.current_line);
                if self.lines.len() >= 50 {
                    self.lines.pop_front();
                }
                self.lines.push_back(stripped);
                self.current_line.clear();
            } else {
                self.current_line.push(c);
            }
        }
    }

    fn recent_lines(&self) -> Vec<String> {
        self.lines.iter().cloned().collect()
    }
}

fn write_status(args: &Args, agent_status: AgentStatus, activity: &str, start_time: Instant) {
    let status_file = StatusFile {
        pane_id: args.id.clone(),
        status: agent_status,
        activity: activity.to_string(),
        prompt: args.prompt.clone().unwrap_or_default(),
        slug: args
            .worktree
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        elapsed_secs: start_time.elapsed().as_secs(),
        updated_at: epoch_timestamp(),
        pid: std::process::id(),
        project: args.project.clone(),
    };

    let json = match serde_json::to_string_pretty(&status_file) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("zmux-wrapper: failed to serialize status: {e}");
            return;
        }
    };

    let status_path = args.status_dir.join("status.json");
    if let Err(e) = atomic_write(&status_path, json.as_bytes()) {
        eprintln!("zmux-wrapper: failed to write status file: {e}");
    }
}

fn epoch_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}", dur.as_secs())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    // Ensure status directory exists
    std::fs::create_dir_all(&args.status_dir)?;

    let start_time = Instant::now();

    // Write initial status
    write_status(&args, AgentStatus::Starting, "launching...", start_time);

    // Set up PTY
    let pty_system = native_pty_system();

    let size = get_terminal_size();
    let pair = pty_system.openpty(size)?;

    // Build command: claude in interactive mode
    let mut cmd = CommandBuilder::new("claude");
    cmd.cwd(&args.worktree);

    // Spawn child in PTY
    let child = pair.slave.spawn_command(cmd)?;
    drop(pair.slave);

    let child_pid = child.process_id().unwrap_or(0);
    let child = Arc::new(Mutex::new(child));

    // Get reader/writer from master, then keep master alive for resize
    let mut reader = pair.master.try_clone_reader()?;
    let writer = Arc::new(std::sync::Mutex::new(pair.master.take_writer()?));
    let master = Arc::new(std::sync::Mutex::new(pair.master));

    let buffer = Arc::new(Mutex::new(OutputBuffer::new()));
    let process_alive = Arc::new(std::sync::atomic::AtomicBool::new(true));

    // Task: Read PTY output -> stdout + buffer
    let buf_clone = buffer.clone();
    let alive_clone = process_alive.clone();
    let output_task = tokio::task::spawn_blocking(move || {
        let mut stdout = std::io::stdout();
        let mut read_buf = [0u8; 4096];
        loop {
            match reader.read(&mut read_buf) {
                Ok(0) => break,
                Ok(n) => {
                    let data = &read_buf[..n];
                    let _ = stdout.write_all(data);
                    let _ = stdout.flush();

                    if let Ok(text) = std::str::from_utf8(data) {
                        let mut buf = buf_clone.blocking_lock();
                        buf.push_data(text);
                    }
                }
                Err(_) => break,
            }
        }
        alive_clone.store(false, std::sync::atomic::Ordering::Relaxed);
    });

    // Task: stdin -> PTY input (shares writer via Arc<Mutex>)
    let writer_input = writer.clone();
    let input_task = tokio::spawn(async move {
        let mut stdin = tokio::io::stdin();
        let mut read_buf = [0u8; 1024];
        loop {
            match stdin.read(&mut read_buf).await {
                Ok(0) => break,
                Ok(n) => {
                    let data = read_buf[..n].to_vec();
                    let w = writer_input.clone();
                    // Write in blocking context since it's a std::io::Write
                    let ok = tokio::task::spawn_blocking(move || {
                        let mut guard = w.lock().unwrap();
                        guard.write_all(&data).is_ok()
                    })
                    .await
                    .unwrap_or(false);
                    if !ok {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    // Task: Send initial prompt after detecting Claude startup (only if prompt provided)
    let prompt_task = if let Some(prompt) = args.prompt.clone() {
        let buf_clone2 = buffer.clone();
        let writer_prompt = writer.clone();
        Some(tokio::task::spawn_blocking(move || {
            let start = Instant::now();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(500));

                let buf = buf_clone2.blocking_lock();
                let lines = buf.recent_lines();
                let ready = lines.iter().any(|l| {
                    let t = l.trim();
                    t.starts_with('❯') || t.starts_with('>') || t.contains("What can I help")
                });
                drop(buf);

                if ready || start.elapsed().as_secs() > 30 {
                    let mut guard = writer_prompt.lock().unwrap();
                    let _ = guard.write_all(prompt.as_bytes());
                    let _ = guard.write_all(b"\n");
                    let _ = guard.flush();
                    break;
                }
            }
        }))
    } else {
        None
    };

    // Task: Signal handling
    let alive_sig = process_alive.clone();
    let master_sig = master.clone();
    let signal_task = tokio::spawn(async move {
        let mut signals = Signals::new([SIGTERM, SIGINT, SIGWINCH]).expect("signal handler");
        use futures_lite::StreamExt;
        while let Some(sig) = signals.next().await {
            match sig {
                SIGTERM | SIGINT => {
                    if child_pid > 0 {
                        unsafe {
                            libc::kill(-(child_pid as i32), sig);
                        }
                    }
                    break;
                }
                SIGWINCH => {
                    let new_size = get_terminal_size();
                    if let Ok(m) = master_sig.lock() {
                        let _ = m.resize(new_size);
                    }
                }
                _ => {}
            }
        }
        alive_sig.store(false, std::sync::atomic::Ordering::Relaxed);
    });

    // Task: Periodic status updates
    let buf_clone3 = buffer.clone();
    let alive_status = process_alive.clone();
    let args_ref = Arc::new(args);
    let args_status = args_ref.clone();
    let status_task = tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;

            let running = alive_status.load(std::sync::atomic::Ordering::Relaxed);
            let buf = buf_clone3.lock().await;
            let lines = buf.recent_lines();
            drop(buf);

            let agent_status = detect_status(&lines, running);
            let activity = extract_activity(&lines);

            write_status(&args_status, agent_status, &activity, start_time);

            if !running {
                break;
            }
        }
    });

    // Wait for child process to exit
    let exit_status = {
        let mut child_guard = child.lock().await;
        child_guard.wait()
    };

    process_alive.store(false, std::sync::atomic::Ordering::Relaxed);

    let final_status = match exit_status {
        Ok(status) => {
            if status.success() {
                AgentStatus::Done
            } else {
                AgentStatus::Dead
            }
        }
        Err(_) => AgentStatus::Dead,
    };

    write_status(&args_ref, final_status, "process exited", start_time);

    output_task.await.ok();
    input_task.abort();
    if let Some(task) = prompt_task {
        task.await.ok();
    }
    signal_task.abort();
    status_task.abort();

    Ok(())
}

fn get_terminal_size() -> PtySize {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let (rows, cols) = unsafe {
        if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) == 0
            && ws.ws_row > 0
            && ws.ws_col > 0
        {
            (ws.ws_row, ws.ws_col)
        } else {
            (24, 80)
        }
    };
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}
