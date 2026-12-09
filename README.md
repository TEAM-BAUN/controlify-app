# Controlify

**Serverless (P2P)** remote screen sharing, control and file transfer
between computers on the same network. PySide6 (Qt 6) + stdlib sockets.

## Controlify 2.0 (Rust, in progress)

Controlify 2.0 is a rewrite in Rust with a [GPUI](https://www.gpui.rs) UI. It
does the same job as 1.x (screen sharing, remote mouse and keyboard control,
file transfer between computers on the same network), but the connection is
encrypted (Noise) and both sides confirm a 6-digit verification code. A
computer is visible to others only while "Receive requests" is on. The 2.0
protocol is not compatible with 1.x. The 1.x Python app below stays in this
repository until 2.0 ships.

```bash
cargo run -p controlify-app --release
```

Requirements:

- A stable Rust toolchain (`rust-toolchain.toml` pins the channel).
- macOS: grant Screen Recording and Accessibility to the app (or to the
  terminal you run it from) in System Settings. The app shows a guide on
  first run.
- Windows: nothing extra. Windows of elevated apps cannot be controlled
  unless Controlify runs elevated too.
- Linux: X11 is fully supported. Wayland can share the screen but cannot be
  controlled. Install the build libraries first:

  ```bash
  sudo apt-get install -y libxcb1-dev libxrandr-dev libdbus-1-dev \
    libpipewire-0.3-dev libwayland-dev libegl-dev libgbm-dev libclang-dev \
    pkg-config libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev \
    libvulkan-dev libfontconfig-dev libfreetype-dev
  ```

Tests: `cargo test --workspace`.

## Controlify 1.x (Python)

The sections below describe the current Python app.

## Download

Ready-made binaries (Windows / macOS / Linux) can be downloaded from the
[Releases](../../releases) page. To run from source, see below.

## How does it work?

- On startup, each client announces itself to the LAN with a UDP broadcast;
  the "Aktif Bilgisayarlarım" list is fed by these announcements. No server,
  registration or internet connection is needed.
- Once connected, a direct TCP session opens between the two clients: screen
  images (JPEG), mouse events and file chunks flow over this single
  connection with a length-prefixed binary protocol.

## Requirements

- [uv](https://docs.astral.sh/uv/) (manages the dependencies and the Python version automatically)

## Usage

```bash
uv run app.py
```

On the first run, uv automatically installs the required Python version and
all dependencies (PySide6, mss, pynput).

Open the app on two computers on the same LAN; the IDs appear in the list.
Double-click and start a session with "Bağlan".

> On macOS, screen recording and mouse control need the "Screen Recording"
> and "Accessibility" permissions in System Settings.

## Test

```bash
uv run python tests/test_network.py
```

## Building a binary

```bash
uv run pyinstaller controlify.spec
```

The output goes under `dist/`. When a `v*` tag is pushed, GitHub Actions
builds binaries for three platforms and adds them to the Release.

## Notes

- Discovery uses UDP port 54545; the session port is taken dynamically from the operating system.
- Connections are unencrypted and unauthenticated. Use them only on local
  networks you trust.

## Developers

- Ahmet Yusuf Başaran
- Yusufcan Günay
