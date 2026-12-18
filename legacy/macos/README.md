# Archived Swift/macOS implementation

This directory preserves the pre-Rust application for comparison and rollback. The active project, documentation, and CI live at the repository root. The old workflow below is archived as `swift-workflow.yml` and is no longer an active GitHub Actions workflow. To build this version, run Swift/Xcode commands from this directory.

# AutoTyper (`typer`)

**AutoTyper** is a lightweight, native macOS menu bar utility designed to bypass remote screen-sharing clipboard limitations. When controlling a remote participant's screen in applications like Zoom, Microsoft Teams, or Webex, direct clipboard sharing is often disabled or unsupported.

AutoTyper acts as a virtual human keyboard, taking your local clipboard contents and simulating throttled hardware keystrokes line-by-line directly into the remote session or active target application.

---

## Key Features

* **Menu Bar Status Item:** Lives unobtrusively in your macOS status bar (`MenuBarExtra`).
* **Global Hotkey Support:** Trigger typing instantly with **`Control` + `Option` + `V`** (`⌃ ⌥ V`).
* **Copy from Screen:** Press **`Control` + `Option` + `C`** (`⌃ ⌥ C`) or choose **Copy from Screen** in the menu, then drag a rectangle to copy text from any visible content, including images and remote screens. Uses on-device Apple Vision OCR.
* **Focus Safety Switch:** Automatically cancels typing the exact millisecond you switch windows or click away, preventing text leakage into unrelated applications.
* **Native Keycode Injection:** Uses US physical keycodes for printable ASCII, Return, and Tab, with explicit Shift press/release events for uppercase letters and shifted symbols.
* **Throttled Delivery:** Spaces key and modifier transitions by 10ms, with another 20ms between characters, to give remote sessions time to process events.
* **Smart App Targeting:** Automatically detects and filters active remote desktop/meeting apps (Zoom, Teams, Webex, VS Code).

---

## Requirements

* **macOS:** 14.0 (Sonoma) or newer.
* **Xcode:** Version 15.0 or newer (for building from source).
* **Permissions:** **Accessibility** privileges enabled in System Settings. **Screen Recording** permission is also required for Copy from Screen.

---

## Build & Setup Instructions

### Download a CI build

After a successful build, open **GitHub → Actions → Swift → the workflow run → Artifacts** and download `typer-macos-universal`. Extract the artifact, then extract `typer-macos-universal.zip` to get `typer.app`. The app supports Apple Silicon and Intel Macs running macOS 14 or newer. Builds use ad-hoc signing and are not Apple-notarized; macOS may require approval in **System Settings → Privacy & Security** before opening the app. Grant Accessibility permission as described below.

The workflow runs automatically on pushes to `main` and `feature/copy-from-screen`. To test and build another branch, open **GitHub → Actions → Swift → Run workflow** and select that branch. Manual runs upload an Actions artifact.

Every successful push to `main` updates the `build-main` rolling prerelease with the app ZIP, SHA-256 checksum, and built commit. The rolling release tag stays at the commit that first created it. Use the commit in the release notes to identify the current download.

### 1. Clone & Open Project
1. Clone or download this repository.
2. Open `typer.xcodeproj` in Xcode.

### 2. Configure App Agent Mode (Hide Dock Icon)
To ensure the app only runs in the menu bar without appearing in the Dock:
1. Open the project configuration in Xcode.
2. Go to the **Info** tab.
3. Verify or add the key: `Application is agent (UIElement)` set to `YES`.

### 3. Build & Run
1. Select your target (My Mac) and press **`Cmd + R`** to build and run the app.

---

## Granting Accessibility Permissions

Because AutoTyper injects low-level system keyboard events (`CGEvent`) and listens for global hotkeys (`NSEvent`), macOS security requires explicit Accessibility authorization.

1. Open **System Settings** > **Privacy & Security** > **Accessibility**.
2. Click the **`+` (Plus)** button at the bottom of the list.
3. Locate and select **`typer.app`** (or select **Xcode** if running directly from the IDE during development).
4. Ensure the toggle switch next to **`typer`** is enabled (blue).

> **Note:** If you re-compile or clean-build the project in Xcode, macOS may invalidate the previous binary signature. If typing stops working, remove `typer` from the Accessibility list using the **`-` (Minus)** button and re-add it.

---

## How to Use

1. Copy any text or code snippet to your local clipboard (`Cmd + C`).
2. Focus the target window (e.g., Zoom Screen Share window or VS Code).
3. Trigger typing in one of two ways:
   * Press **`Control` + `Option` + `V`** (`⌃ ⌥ V`).
   * Click the **AutoTyper** menu bar icon (`keyboard`) and select your target application from the drop-down menu.
4. AutoTyper will bring the target window to the front and type out your clipboard contents.

For remote typing, select **English (US)** as the active input layout on the remote computer. Physical key events are interpreted using that computer's layout. Non-ASCII characters retain Unicode event delivery for compatible local apps; remote apps may not forward that text correctly. Only one typing run can be active at a time.

To check a remote session, type `-D | \\ { [ } ] ABC xyz !@#$%^&*()_+` into an empty text editor and compare the result. Automated tests check the key mapping, Shift event order, and release of held keys when focus changes; they do not exercise Zoom forwarding.

---

## Copy from Screen

1. Choose **Copy from Screen** in the menu or press **Control + Option + C** from any application (the global shortcut requires Accessibility permission).
2. On first use, allow typer in **System Settings → Privacy & Security → Screen Recording** (called **Screen & System Audio Recording** on newer macOS versions), then restart typer.
3. Click and drag a rectangle around the text you want, then release the mouse. Press **Escape** to cancel.
4. Recognized text is copied to your clipboard, ready to paste or auto-type. Images and remote-session text work too; recognition accuracy depends on text size and clarity.

Recognition runs locally with Apple Vision; nothing is uploaded. Temporary captures are deleted after processing. Cancelling or finding no text leaves the clipboard unchanged. Protected content may not be capturable.

The Xcode app is intentionally not App Sandbox-enabled: the system interactive `screencapture` tool needs access outside an app sandbox. macOS Screen Recording and Accessibility privacy permissions still apply.

## Target Applications

By default, AutoTyper is configured to recognize:
* **Visual Studio Code** (`com.microsoft.VSCode`)
* **Zoom** (`us.zoom.xos`)
* **Microsoft Teams (New)** (`com.microsoft.teams2`)
* **Microsoft Teams (Classic)** (`com.microsoft.teams`)
* **Cisco Webex** (`com.cisco.webexmeetingsapp`)

You can add additional target bundle identifiers in `TyperLogic.swift` under the `targetBundleIDs` set.

## Command Line Build (`xcodebuild`)

You can build the project from Terminal using `xcodebuild`:

```bash
# Clone and enter directory
cd /path/to/typer

# Build Release binary to a local ./build folder
xcodebuild build \
  -project typer.xcodeproj \
  -scheme typer \
  -configuration Release \
  -derivedDataPath ./build

# Launch the built application
open ./build/Build/Products/Release/typer.app
```
