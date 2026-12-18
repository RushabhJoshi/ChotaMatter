# ChotaMatter

**ChotaMatter** is a native desktop client for [Mattermost](https://mattermost.com/) workspaces, written in Rust and built with [GPUI Kit](https://crates.io/crates/gpui-kit).

## Features

- **Authentication & Session Persistence**: Sign in with your Mattermost server URL, username/email, and password. Sessions are stored securely in your OS keyring (`Secret Service` on Linux).
- **Real-Time Messaging & Threads**: Channel timelines, message composer with drafts, emoji reactions, message forwarding, and threaded replies powered by Mattermost's REST API and WebSocket events.
- **Teams & Sidebar Navigation**: Switch between teams, filter channels, toggle unread-only view, and use server-synced unread grouping.
- **Search**: Search messages and channels across your workspace.
- **User Settings**: Configure Display, Sidebar, Advanced, and Notification settings synced with your Mattermost server.
- **Desktop Notifications & Sound Alerts**: Native desktop notifications (`notify-rust`) and built-in notification sounds.

## Installation Guide for Ubuntu

### 1. Install System Dependencies

Update your package index and install the build tools and Linux libraries required by GPUI, X11/Wayland, font rendering, and TLS/crypto dependencies:

```bash
sudo apt update
sudo apt install -y \
  build-essential \
  cmake \
  curl \
  git \
  pkg-config \
  libfontconfig1-dev \
  libfreetype-dev \
  libwayland-dev \
  libxcb1-dev \
  libxcb-xkb-dev \
  libxkbcommon-dev \
  libxkbcommon-x11-dev
```

> **Runtime notes for Ubuntu:**
> - **Graphics**: GPUI uses Vulkan for GPU-accelerated rendering. Ensure working Vulkan drivers are installed (e.g., `mesa-vulkan-drivers` for Intel/AMD, or the proprietary NVIDIA driver).
> - **Keyring**: Session persistence uses the freedesktop Secret Service API (provided by GNOME Keyring or KWallet on standard Ubuntu desktops).
> - **Notification sounds**: Audio playback on Linux uses `pw-play` (PipeWire), `paplay` (PulseAudio), or `aplay` (ALSA, from `alsa-utils`).

### 2. Install Rust

ChotaMatter uses Rust **2024 edition** (requires Rust 1.85 or newer). If you do not have Rust installed, install it via `rustup`:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

If you already have `rustup`, make sure your toolchain is up to date:

```bash
rustup update stable
```

### 3. Clone and Build

Clone the repository and build the release binary:

```bash
git clone https://github.com/RushabhJoshi/ChotaMatter.git
cd ChotaMatter
cargo build --release
```

The compiled binary will be located at `target/release/matter_most`.

### 4. Run ChotaMatter

Run directly with Cargo:

```bash
cargo run --release
```

Or install the binary into `~/.local/bin` (make sure `~/.local/bin` is in your `PATH`):

```bash
mkdir -p ~/.local/bin
cp target/release/matter_most ~/.local/bin/chotamatter
chotamatter
```

## Development

Common Cargo commands from the repository root:

```bash
cargo check        # Type-check without building a binary
cargo test         # Run unit tests
cargo fmt --check  # Verify formatting
cargo run          # Build and launch in debug mode
```
