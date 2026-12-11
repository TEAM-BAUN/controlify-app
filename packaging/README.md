# Packaging

## Microsoft Store

`windows/msix.ps1 -Version <x.y.z>` builds `dist/Controlify-<x.y.z>-windows-x64.msix` on Windows (Rust toolchain and Windows SDK required). The Store signs the package. The C runtime is linked statically (`.cargo/config.toml`, `+crt-static`) because the package ships no VC++ runtime; the script fails if the exe imports `VCRUNTIME140.dll`. The identity comes from the repository variables `MSIX_IDENTITY_NAME`, `MSIX_PUBLISHER` and `MSIX_PUBLISHER_DISPLAY_NAME`, copied exactly from Partner Center > App identity. If any is empty, the script uses a placeholder identity and prints `PLACEHOLDER IDENTITY`; the Store rejects such a package.

Justification for the `runFullTrust` restricted capability:

> Controlify is a LAN screen sharing and remote control app. It captures the screen with Windows Graphics Capture and injects the remote user's mouse and keyboard input with SendInput, which needs a full-trust desktop process.
