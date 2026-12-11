# Controlify

**Serverless (P2P)** remote screen sharing, mouse and keyboard control and
file transfer between computers on the same network.

Controlify 2.0 is written in Rust with a [GPUI](https://www.gpui.rs) UI and is
still in progress. The connection is encrypted (Noise) and both sides confirm
a 6-digit verification code. A computer is visible to others only while
"Receive requests" is on.

## Install

Packages are on the GitHub releases page.

- macOS 12.3 or later: download the `.dmg`, drag Controlify to Applications
  and run it from there. On first run, grant Screen Recording and
  Accessibility; the app opens a guide.
- Windows: Microsoft Store (listing pending).
- Linux (x86_64, glibc 2.39 or later: Ubuntu 24.04+, Debian 13+, Fedora
  40+): make the AppImage executable (`chmod +x Controlify-*.AppImage`) and
  run it. It needs Vulkan and the FUSE 2 library (`libfuse2`, named
  `libfuse2t64` on Ubuntu 24.04); without FUSE, run it with
  `--appimage-extract-and-run`. On Wayland, the computer can share its screen
  but cannot be controlled.

## Run from source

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

## Notes

- Discovery uses UDP port 54545; sessions use TCP port 54546 (or a dynamic
  port when it is taken).
- Controlify 1.x was a Python (PySide6) app. It was removed on 2026-12-10 and
  lives in the git history before that change. Its protocol is not
  compatible with 2.0.

## Developers

- Ahmet Yusuf Başaran
- Yusufcan Günay
