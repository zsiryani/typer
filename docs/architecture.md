# Rust architecture

## Layout

- `src/core.rs`: text normalization, persisted settings schema, USB HID-based US key planning, cancellable typing, and key cleanup. Independent of desktop APIs.
- `src/ui.rs`: native tray menus, clipboard, shortcut registration, persisted settings, and operation coordination.
- `src/ui/view.rs`: themed egui settings/preview, Preferences and Applications tabs, cards, and keyboard-focusable toggle controls.
- `src/ui/wake.rs`: cross-thread UI notifications and the hidden-Windows-window wakeup/heartbeat.
- `src/targets.rs`: pure application-metadata discovery and allowlist. A discoverable candidate is separate from a verified keyboard destination.
- `src/permissions.rs`: permission snapshot/attention model, shared by tray warnings and the Settings banner.
- `src/platform/mod.rs`: target identity and shared activation/typing orchestration.
- `src/platform/macos.rs`: AppKit application discovery, Accessibility window identity, CoreGraphics injection, system region selection, and Apple Vision OCR. No Swift helper is required.
- `src/platform/windows.rs`: Win32 window/process discovery, scan-code injection, region-selection overlay, GDI capture, and WinRT OCR.
- `assets/`: shared app/tray images copied from the original application.
- `packaging/macos/`: universal app-bundle assembly and agent-mode Info.plist.
- `legacy/macos/`: archived Swift implementation, tests, Xcode project, and previous workflow.

## Event and operation model

The application starts with its root viewport hidden and inactive and keeps Settings closed until explicitly requested (or an operation/preview needs UI). The update loop reissues hidden visibility to override eframe's initial first-paint reveal. Missing permissions at launch are reported through the tray, not by opening Settings.

The main thread owns the UI, tray, clipboard, settings, and state machine:

```text
Idle → Preparing → Preview → Typing → Idle
Idle → Preparing → Typing → Idle            (preview disabled)
Idle → Capturing → Idle
```

Only Idle accepts a new typing or capture request. Preparation snapshots clipboard text and resolves a tray-selected candidate to a verified native window on a worker; on macOS this can activate the selected application before preview. Hotkeys instead pin the exact foreground window immediately, before asynchronous work, and refuse a later window rather than silently retargeting it, including with preview disabled. Preview retains that exact target identity and text, so later clipboard changes do not replace the text being reviewed. Closing/cancelling preview drops that pending request. A stop request during preparation is not reset when a worker finishes or the preview is confirmed.

Tray item IDs are stable across menu rebuilds, so commands from an already-open native popup still dispatch after a worker completion replaces the current menu. Menu and global-hotkey callbacks send messages to the UI and explicitly wake egui. The stop hotkey also sets an atomic cancellation flag immediately. Workers send completion messages and wake egui; they do not manipulate UI objects or the clipboard.

On Windows, egui repaint requests alone can leave a hidden Win32 window without a WM_PAINT dispatch. The wake helper posts an asynchronous WM_PAINT to this process's own window so winit/eframe can run the update loop without showing it or stealing target focus. A 500 ms heartbeat also keeps discovery/operation state progressing while hidden. Shutdown stops the heartbeat and prevents retained callback/worker handles from posting more messages. A native regression test verifies a hidden window receives notification without becoming visible.

Settings / Status remains available during typing. Opening it explicitly cancels preparation/typing before focusing our UI, then lets the worker release keys and report completion. The main thread consumes that reply and unlocks controls. Opening Settings during preview cancels that pending preview. Other operation-changing actions and Quit stay disabled while a worker is active.

Typing waits for target activation, then waits up to three seconds for trigger modifiers to be released. The core checks cancellation and focus before a new key press, after Shift transitions, and after releasing keys. A delivery guard tracks owned keys and releases them on all normal/error/cancellation exits and during unwinding. Release is best-effort: an OS refusing injection can also refuse cleanup.

UI Quit is disabled while a worker is active. Stop typing and wait for cleanup before quitting. Screen selection is cancelled with Escape (or right-click on Windows).

## Platform boundaries

### Keyboard

The shared keymap uses USB HID usages. Each backend translates those to macOS ANSI keycodes or Windows scan codes; the macOS numeric keycodes are not reused on Windows. Shift is an explicit key transition, not just a Unicode transformation.

Non-ASCII characters remain whole Rust Unicode scalar values through planning. Backends encode the complete scalar as UTF-16 for native Unicode events. Such events are not guaranteed to traverse remote-session software.

### Focus

Windows captures a particular `HWND` plus its owner PID. Activation refuses stale windows, and each continuation check verifies the foreground window and PID.

macOS lists supported running applications using NSWorkspace metadata only. Inactive apps or failed AX queries must not disappear from discovery. On explicit selection, a worker opts into `AXManualAccessibility` where supported (for deferred Electron/Chromium accessibility), activates the selected application, and retries focused-window inspection for up to two seconds. Missing permission or unavailable AX windows produce an explicit error, including the AX error code, instead of an empty target list.

Preparation captures a retained AX focused-window reference and compares it with `CFEqual` during delivery, together with the frontmost PID. AX references are immutable CoreFoundation objects retained for the run; no AppKit object is sent between threads. Queries have a 250 ms messaging timeout and fail closed. App activation after preview is refused if its remembered focused window differs from the preview target. There is no application-only fallback for typing.

These checks are not atomic with global input injection and do not detect a change of editor/control within the same window. No backend can promise zero leakage into another control/window.

### Screen OCR

macOS reuses the native interactive selector and Apple Vision, preserving local recognition and language detection. A scoped temporary image is deleted on success, cancellation, or error.

Windows runs a temporary native topmost, translucent overlay across the virtual desktop. Mouse positions are physical desktop coordinates. Escape/right-click cancel. The overlay is destroyed before capturing the selected area; recognition uses a WinRT MTA worker and Windows OCR languages. GDI resources and WinRT initialization use scoped cleanup. There is no screenshot file on Windows.

## Permission feedback

macOS snapshots `AXIsProcessTrusted` and `CGPreflightScreenCaptureAccess` without requesting grants or showing dialogs. The main thread refreshes the snapshot every two seconds and rebuilds the menu when it changes. Missing Accessibility/Screen Recording grants produce clickable, red native menu rows with stable IDs. Muda's native NSMenu handle is borrowed only on the main thread; an NSAttributedString with systemRedColor styles those warnings. The Settings view uses the same snapshot for a red banner and fix/recheck buttons. Explicit Check Permissions Again also refreshes the snapshot without showing our window. This diagnoses revoked grants; it does not bypass TCC or fix ad-hoc signing.

Windows does not require these macOS privacy grants. UIPI and Windows OCR language availability continue to be handled by the relevant operations.

## Configuration

`directories::ProjectDirs` selects the per-user configuration directory; `settings.json` contains preview, final-return, and character-delay options only. Serde supplies defaults for missing fields. Invalid settings are reported and fall back to safe defaults. Delay is bounded by the engine even if a file is edited manually.

Settings from the Swift app's UserDefaults are not migrated. The clipboard and recognized text are not persisted by AutoTyper except for writing recognized text to the OS clipboard. OS clipboard history and third-party clipboard tools may retain that text independently.

## Distribution and remaining validation

CI builds a universal ad-hoc-signed macOS app and an unsigned portable Windows executable ZIP. Public signing/notarization, installers, automatic updates, and single-instance enforcement are not implemented. Run only one instance; shortcut registration conflicts are reported in the settings window.

Cross-target compilation validates Rust/API usage but not runtime behavior, privacy permissions, GPU/window creation, native packaging, OCR language deployment, or remote-client forwarding. Follow `docs/testing.md` before treating this rewrite as release-ready.
