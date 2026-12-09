# Controlify

**Serverless (P2P)** remote screen sharing, control and file transfer
between computers on the same network. PySide6 (Qt 6) + stdlib sockets.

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
