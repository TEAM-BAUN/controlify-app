# Packaging

## Microsoft Store

`windows/msix.ps1 -Version <x.y.z>` builds `dist/Controlify-<x.y.z>-windows-x64.msix` on Windows (Rust toolchain and Windows SDK required). The Store signs the package. The C runtime is linked statically (`.cargo/config.toml`, `+crt-static`) because the package ships no VC++ runtime; the script fails if the exe imports `VCRUNTIME140.dll`. The identity comes from the repository variables `MSIX_IDENTITY_NAME`, `MSIX_PUBLISHER` and `MSIX_PUBLISHER_DISPLAY_NAME`, copied exactly from Partner Center > App identity. If any is empty, the script uses a placeholder identity and prints `PLACEHOLDER IDENTITY`; the Store rejects such a package.

Justification for the `runFullTrust` restricted capability:

> Controlify is a LAN screen sharing and remote control app. It captures the screen with Windows Graphics Capture and injects the remote user's mouse and keyboard input with SendInput, which needs a full-trust desktop process.

## Secrets and variables

Set these in the GitHub repository settings (Settings > Secrets and variables > Actions). The release workflow (`.github/workflows/release.yml`) passes each one only to the step that uses it.

Secrets (macOS signing and notarization, read by `macos/bundle.sh`):

| Secret | Where it comes from |
| --- | --- |
| `MACOS_CERTIFICATE` | The Developer ID Application certificate with its private key, exported from Keychain Access as a `.p12`. Export it with its certificate chain (the Developer ID intermediate certificate). Store it base64-encoded on one line: `base64 -i cert.p12 \| pbcopy`. |
| `MACOS_CERTIFICATE_PASSWORD` | The password chosen when exporting the `.p12`. |
| `MACOS_SIGNING_IDENTITY` | The certificate's full name, `Developer ID Application: <name> (<TEAMID>)` (`security find-identity -v -p codesigning`). |
| `APPLE_NOTARIZATION_KEY` | An App Store Connect API key (Users and Access > Integrations > App Store Connect API), downloaded once as `AuthKey_<id>.p8`, base64-encoded on one line: `base64 -i AuthKey_<id>.p8 \| pbcopy`. |
| `APPLE_NOTARIZATION_KEY_ID` | That key's Key ID. |
| `APPLE_NOTARIZATION_ISSUER_ID` | The Issuer ID shown above the key list. |

Without `MACOS_CERTIFICATE` the DMG is signed ad hoc and not notarized, and the workflow drafts no release.

Variable (not a secret), read by `macos/bundle.sh`: `MACOS_TEAM_ID`, the 10-character Apple Team ID of the signing team (Apple Developer > Membership details). A signed build fails unless it is set, the team in `MACOS_SIGNING_IDENTITY` equals it, and the app's designated requirement names it. Changing it means every user re-grants Screen Recording and Accessibility (see [Signing team](#signing-team)).

Variables (not secrets), read by `windows/msix.ps1`: `MSIX_IDENTITY_NAME`, `MSIX_PUBLISHER`, `MSIX_PUBLISHER_DISPLAY_NAME`, copied exactly from Partner Center > App identity (Package/Identity/Name, Package/Identity/Publisher, Package/Properties/PublisherDisplayName).

## Signing team

macOS Screen Recording and Accessibility grants are tied to the app's designated requirement: the bundle ID `com.controlify.app` plus the Developer ID Team ID. Sign every release with the same Apple developer team. Switching teams makes every user re-grant both permissions, and until they do the app silently cannot capture the screen or control input. Decide the team before the first signed release. `MACOS_TEAM_ID` pins it: replacing the signing secrets with another team's fails the build until the variable is changed on purpose.

## Release steps

Before the first tag: set every secret and variable above, then run the Release workflow by hand on `master` (Actions > Release > Run workflow). That run signs and notarizes the DMG but drafts nothing. Download its `macos` artifact and check the DMG with `spctl -a -vv -t open --context context:primary-signature Controlify-<version>-macos-universal.dmg` and `xcrun stapler validate Controlify-<version>-macos-universal.dmg`, then mount it and run `spctl -a -vv /Volumes/Controlify/Controlify.app` (expect `accepted` and `source=Notarized Developer ID`). Tag only after both pass.

1. Set the same new version in `crates/controlify-net/Cargo.toml`, `crates/controlify-platform/Cargo.toml` (also its `controlify-net` dependency) and `crates/controlify-app/Cargo.toml` (also its path dependencies), run `cargo check` so `Cargo.lock` follows, and commit.
2. Tag the commit `vX.Y.Z` and push the tag: `git tag vX.Y.Z && git push origin vX.Y.Z`. The `version` job fails unless the tag is `v` plus the `controlify-app` version (`check-version.sh`).
3. The workflow builds the three packages and, when the DMG is signed and notarized, drafts a GitHub release with the DMG, the AppImage and `SHA256SUMS`.
4. Check the draft: download each file, compare it with `SHA256SUMS`, install the DMG on a Mac and the AppImage on Linux and start them.
5. Publish the draft.
6. Download the `windows` artifact from the workflow run and upload the `.msix` to Partner Center (the app's submission > Packages). When asked about the `runFullTrust` restricted capability, use the justification above.

A manual run (Actions > Release > Run workflow) is a dry run: it builds and uploads the three packages as workflow artifacts and drafts nothing.

## Local runs

- `check-version.sh vX.Y.Z` checks a tag against the crate version; `test-check-version.sh` tests it.
- `macos/bundle.sh <version>` on macOS builds `dist/Controlify-<version>-macos-universal.dmg` (both Rust targets installed: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`). Without the signing variables it signs ad hoc and prints `UNSIGNED BUILD`. `macos/test.sh` tests its signature check.
- `windows/msix.ps1 -Version <version>` on Windows, see above.
- `linux/appimage.sh <version>` on x86_64 Linux builds `dist/Controlify-<version>-x86_64.AppImage`. It needs the CI apt list plus `libfuse2t64` (`libfuse2` before Ubuntu 24.04), `file` and `desktop-file-utils`. The release builds it on Ubuntu 24.04, so the AppImage needs glibc 2.39 or later (Ubuntu 24.04+, Debian 13+, Fedora 40+); Ubuntu 22.04 cannot build it (xcap's PipeWire bindings need newer headers).
- `icons.sh` regenerates every icon from `assets/logo/logo.svg`.

## Action pins

`.github/workflows/release.yml` pins every action to a full commit SHA, with the version in a trailing comment, and uses no cache, because the macOS job holds the signing secrets. To bump a pin, take the commit of the new tag (`gh api repos/<owner>/<repo>/commits/<tag> --jq .sha`) and update the SHA and the comment together. For `dtolnay/rust-toolchain`, pin a commit on its `master` branch (keep `toolchain: stable`): the `stable` branch tip is not in master's history and is eventually garbage-collected.
