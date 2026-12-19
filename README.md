# AutoTyper — Rust edition

A macOS menu bar / Windows system tray utility that types your clipboard as throttled physical keystrokes into VS Code, Cursor, Zoom, Teams, or Webex. It also copies text from a selected screen region using on-device OCR.

This branch rewrites the application in **Rust**, using **egui/eframe** for preview and settings windows and **tray-icon/muda** for native tray menus. The original Swift application is preserved in [`legacy/macos/`](legacy/macos/).

> **Migration status:** the shared engine is unit-tested, and the macOS and Windows backends have been cross-target type-checked and linted. Native GUI, permissions, OCR, packaging, and remote-session forwarding still require real-device validation. See [the test checklist](docs/testing.md). Do not first test with secrets or a live terminal.

## Features

- Tray menu listing supported running applications on macOS and supported windows on Windows.
- **Ctrl+Alt+V:** type the clipboard into the active supported target. On macOS, Alt is Option.
- **Ctrl+Alt+C:** drag a screen region and copy its recognized text.
- **Ctrl+Alt+Escape:** stop typing. Escape cancels a preview or screen selection.
- Modern dark settings window with Preferences / Applications tabs, rounded cards, toggle switches, and a read-only clipboard preview enabled by default.
- Normalize CRLF/CR to LF; optionally remove **exactly one** final Return.
- Physical US-keyboard events for printable ASCII, Return, and Tab, including explicit Shift transitions.
- Unicode fallback for other characters, intended for compatible local applications.
- 10 ms between key/modifier transitions, plus a configurable per-character delay (20 ms by default).
- One operation at a time; window-focus checks during typing; release of held keys on cancellation and errors.
- Live red macOS permission warnings in the tray menu and Settings, with shortcuts to fix Accessibility and Screen Recording permissions.
- Local settings persistence. Clipboard contents are not saved to settings or logged.

## Requirements

### macOS

- macOS 14 or newer; Apple Silicon or Intel.
- **Accessibility** permission for typing and target-window inspection.
- **Screen Recording** permission for screen OCR.
- Xcode Command Line Tools and current stable Rust to build.

Install the bundled app in a stable location, then enable it in **System Settings → Privacy & Security → Accessibility / Screen Recording**. Restart after granting permission. Replacing an ad-hoc-signed build may require removing and re-adding its permission entries. Missing grants appear as red, clickable warnings at the top of the tray menu. Status is rechecked automatically; **Check Permissions Again** also refreshes it without opening our Settings window.

### Windows

- Windows 10/11 desktop; x64 is the initial CI distribution target.
- An installed Windows OCR language matching the content. See **Settings → Time & language → Language & region**.
- Current stable Rust and the **Desktop development with C++** Visual Studio Build Tools workload to build with the MSVC toolchain.

Windows restricts input injection into elevated applications and secure desktops. Run the target normally rather than elevating AutoTyper. Signing is not yet configured; downloaded builds may trigger SmartScreen.

## Build and run

On macOS or Windows:

```sh
cargo run --locked --release
```

AutoTyper starts quietly in the menu bar / system tray; it does **not** open Settings at launch. Choose **Settings / Status** from the tray when needed. Preferences and delivery speed are on **Preferences**; target selection is on **Applications**. Close it or choose **Hide to tray** to keep the utility running. Choose **Quit** from the tray to exit; during typing, stop first and wait for key cleanup. **Settings / Status** remains available during typing; opening it stops typing safely before controls unlock. Native tray menus retain OS-controlled styling.

On macOS, use the app bundle below for stable permission management. A terminal-launched development binary can have different privacy-permission behavior.

### Universal macOS app

Run on a Mac:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=14.0
cargo build --locked --release --target aarch64-apple-darwin
cargo build --locked --release --target x86_64-apple-darwin
bash packaging/macos/bundle.sh
open dist/AutoTyper.app
```

The script creates an ad-hoc-signed universal `.app`, ZIP, and checksum. It does **not** notarize the app. Developer ID signing/notarization is required for a smoother public macOS distribution.

### Windows executable

```powershell
cargo build --locked --release
.\target\release\typer.exe
```

The application runs without a console window. The CI ZIP names the executable `AutoTyper.exe`; no installer or code-signing certificate is configured yet.

### CI downloads

The **Rust** GitHub Actions workflow tests/builds native macOS and Windows targets and uploads `typer-macos-universal` and `typer-windows-x64` artifacts. It runs on pushes to `main` and `rewrite/rust-cross-platform`, pull requests, or manual dispatch. This workflow does not publish releases.

## Usage and safety

1. Copy text locally.
2. Focus the intended target window and press **Ctrl+Alt+V**, or choose a target from the tray.
3. AutoTyper resolves the selected window, then shows the preview. On macOS, selecting an app can bring it forward before preview; no keystrokes are sent yet. Review the text and click **Type Text**.
4. Release shortcut modifiers and leave the target focused until delivery finishes.

Use **English (US)** as the receiving computer's keyboard layout (including local targets), and turn **Caps Lock off** on both ends. Physical events are interpreted by the receiving computer's layout and lock-key state. Unicode delivery may work locally but may not be forwarded by remote clients.

On macOS, discovering an application does not depend on Accessibility inspection. If its window cannot be inspected, selecting it reports a specific error instead of silently hiding the app. Screen Recording permission for OCR does not grant Accessibility permission.

The engine checks the foreground window, not merely whether the application is active. Windows uses the foreground `HWND` and process ID; macOS compares retained Accessibility window identities. Changing windows within the same application should therefore stop delivery too. These are polling checks: focus changes can race a key event, so this is a risk reduction, **not an absolute guarantee against text leakage**. Clicking another control within the same window is not detected.

Use **Ctrl+Alt+Escape** to stop. Return and Tab remain real keystrokes: Returns can execute commands, and Tabs can move focus. Preview carefully, especially before typing into terminals or forms.

### Copy from Screen

Press **Ctrl+Alt+C**, drag around text, and release. **Escape** cancels; on Windows, right-click also cancels. Cancelling or finding no text leaves the clipboard unchanged.

- **macOS:** system interactive `screencapture` selection and Apple Vision recognition. Temporary images are deleted after processing.
- **Windows:** native virtual-desktop selection overlay, GDI capture, and Windows OCR. Captures stay in memory; very large regions are rejected.

No recognition service or network upload is used. Protected content may not be capturable. Windows OCR has an image-size limit; choose a smaller region when prompted.

## Development

```sh
cargo fmt --all --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

Shared engine tests also run on Linux, without GUI dependencies. The Linux executable deliberately exits with an unsupported-platform message; Linux desktop support is not implemented.

See [architecture](docs/architecture.md) and [manual validation](docs/testing.md). Existing Swift settings are not automatically imported.
