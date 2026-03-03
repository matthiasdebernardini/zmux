# Minimum required Zellij version
min_zellij := "0.43"

# Default recipe
default: dev

# Check prerequisites
check:
    @zellij --version | grep -qE '0\.(4[3-9]|[5-9][0-9])' \
        || (echo "error: zmux requires Zellij >= {{min_zellij}} (installed: $(zellij --version 2>/dev/null || echo 'not found'))" && exit 1)

# Build native binaries + WASM plugin, install, and run
dev: check build install
    cargo run --release -p zmux-cli

# Build everything (release mode)
build:
    cargo build --release
    cargo build --release --target wasm32-wasip1 -p zmux-plugin

# Copy WASM plugin to Zellij plugin directory
install:
    mkdir -p ~/.config/zellij/plugins
    cp target/wasm32-wasip1/release/zmux-plugin.wasm ~/.config/zellij/plugins/zmux-plugin.wasm
    cp target/release/zmux target/release/zmux-wrapper ~/.cargo/bin/
