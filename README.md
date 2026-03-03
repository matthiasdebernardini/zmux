# zmux

Parallel Claude Code agents in Zellij with git worktree isolation.

Each agent runs in its own Zellij pane with a dedicated git worktree, so multiple agents can work on the same repo simultaneously without stepping on each other.

## Prerequisites

- **Rust** (stable) with the `wasm32-wasip1` target:
  ```sh
  rustup target add wasm32-wasip1
  ```
- **Zellij >= 0.43** — the WASM plugin API requires 0.43+
- **just** — command runner (`brew install just`)

## Build & Install

```sh
just
```

This runs the `dev` recipe which:
1. Checks that Zellij >= 0.43 is installed
2. Builds native binaries (release mode)
3. Builds the WASM plugin for `wasm32-wasip1`
4. Copies the plugin to `~/.config/zellij/plugins/`
5. Launches `zmux`

## Usage

Run `zmux` inside a git repository:

```sh
zmux
```

### Keybindings

| Key     | Action               |
|---------|----------------------|
| `n`     | New agent            |
| `j`/`k` | Navigate up/down    |
| `Enter` | Focus selected pane  |
| `x`     | Close agent          |
| `q`     | Quit                 |
| `?`     | Show help            |

## Hub Mode

Run `zmux` from any directory that is **not** a git repository (e.g. `~/Projects`) to launch in hub mode. zmux will auto-discover git repos in subdirectories.

```sh
cd ~/Projects
zmux
```

Press `n` to see a project picker listing discovered repos, select one, then type your prompt. Each agent gets a worktree inside the selected project.

| Key     | Action (hub mode)          |
|---------|----------------------------|
| `n`     | Pick project, then prompt  |
| `x`     | Close agent + cleanup      |

Agents from different projects coexist in the same session. The sidebar shows each agent prefixed with its project name.

## Architecture

The workspace is split into four crates:

| Crate            | Description                                           |
|------------------|-------------------------------------------------------|
| `zmux-core`      | Shared types and data structures                      |
| `zmux-cli`       | CLI entry point — parses args and launches Zellij     |
| `zmux-wrapper`   | PTY wrapper that runs inside each agent pane          |
| `zmux-plugin`    | Zellij WASM plugin — UI sidebar and agent management  |

`zmux-plugin` compiles to `wasm32-wasip1` and is loaded by Zellij at runtime. The other three crates compile as native binaries.

## License

MIT
