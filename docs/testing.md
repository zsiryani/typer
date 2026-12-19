# Validation checklist

Use disposable text editors and non-sensitive text. Do not start testing with a terminal, credentials, production remote session, or populated form.

## Automated

```sh
cargo fmt --all --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

Linux runs the shared tests without GUI libraries. Native CI compiles each backend and runs the same tests. Tests cover newline normalization, removal of exactly one final Return, ASCII coverage, reported symbol mappings, Shift order, inactive-target cancellation, focus-loss cleanup, injection failure, modifier waiting, settings defaults, and supported-app discovery from metadata without a focused window. They do not inject input into real applications.

For API checking from another supported Rust host:

```sh
rustup target add aarch64-apple-darwin x86_64-pc-windows-gnu
cargo check --locked --target aarch64-apple-darwin
cargo check --locked --target x86_64-pc-windows-gnu
```

Cross-checks are not executable builds or runtime tests. Linking macOS bundles requires a Mac and its SDK; native Windows MSVC builds run in CI/on Windows.

## Both platforms

- [ ] Launching the application stays in the tray/menu bar, without opening Settings or stealing focus. Settings / Status explicitly opens the window; hiding/closing it leaves the tray usable.
- [ ] All three global shortcuts work while AutoTyper is hidden.
- [ ] Preferences / Applications tabs, cards, switches, and preview fit at the minimum window size and high DPI; long target names/status messages do not hide actions.
- [ ] Toggle switches work with mouse and keyboard focus; preview remains selectable but read-only.
- [ ] Shortcut registration conflicts produce a useful status message.
- [ ] Starting a second copy fails to register duplicate shortcuts rather than silently pretending success. Quit the extra instance before testing typing.
- [ ] Target list updates after applications launch, exit, or change windows.
- [ ] Preview matches the prepared clipboard and supports selecting/scrolling text without editing it.
- [ ] Cancel/close preview sends no keyboard events.
- [ ] Confirmation reactivates the correct window; a closed/stale target is rejected.
- [ ] Trigger the typing hotkey and immediately switch windows within the same application: preparation must not retarget the new window, including with preview disabled.
- [ ] Trigger modifiers held down prevent typing until released, or time out safely.
- [ ] A second trigger cannot overlap a preview, typing run, or screen capture.
- [ ] Switch applications during typing: no additional characters should intentionally be started after focus loss is observed; held keys are released.
- [ ] Switch to another window in the same application, including a modal dialog: typing stops.
- [ ] Emergency stop works during a long clipboard run, including shifted symbols. Shift is not stuck afterwards.
- [ ] Settings persist after restart; malformed JSON gives a visible warning.
- [ ] Empty clipboard and a clipboard containing only a stripped Return send nothing.
- [ ] Quit is disabled while a worker is active; stopping first lets cleanup complete.

## Keyboard matrix

First type into local VS Code, then test each actual remote client with a remote US-English text editor:

```text
-D | \ { [ } ] ABC xyz !@#$%^&*()_+
`~1234567890-=[]\;',./
```

Also test tabs, several blank lines, CRLF clipboard text, trailing newlines, and local Unicode such as `café 日本語 🦀`. The local Unicode test must not be interpreted as a promise of remote Unicode forwarding.

Record client/OS versions and results for Zoom, new Teams, Webex, and any remote desktop client you intend to support. Increase per-character delay if events are dropped.

## macOS

- [ ] Test Apple Silicon and Intel builds, ideally on macOS 14 and a current macOS version.
- [ ] Universal bundle launches and has no persistent Dock icon.
- [ ] Without Accessibility permission, supported running applications still appear in the list. Selecting one explains the missing permission instead of reporting no supported windows; granting permission + restart enables target inspection and typing.
- [ ] While AutoTyper is frontmost, inactive VS Code/Cursor/Zoom apps remain listed. Selecting one resolves its window on a worker and shows a preview without typing.
- [ ] Cold-start Electron apps expose their focused window after manual AX opt-in/retry, or show an explicit AX error; they never silently disappear from the list.
- [ ] Screen Recording permission alone permits OCR but does not bypass the Accessibility requirement for typing.
- [ ] Stop during preparation sends no keystrokes, including when a worker reply arrives at the same time.
- [ ] Missing Screen Recording permission prompts correctly; restart after permission change.
- [ ] Screen selection, Escape cancellation, blank image, and multi-line Vision recognition work.
- [ ] Clipboard remains unchanged on cancellation/no recognized text.
- [ ] Temporary `typer-screen-*` directories and their images are removed after recognition or failure.
- [ ] Replacing an ad-hoc-signed app gives actionable permission recovery instructions.
- [ ] Revoke Accessibility, Screen Recording, and both: the corresponding warnings appear in red at the top of the tray menu and in the Settings banner.
- [ ] Clicking each warning opens the correct System Settings privacy pane, not our Settings window.
- [ ] Check Permissions Again updates warnings without opening our Settings; granting/revoking permissions also updates automatically within a few seconds (restart where macOS requires it).
- [ ] An app update with invalidated grants launches quietly with tray warnings, not a settings popup.

## Windows

- [ ] Test Windows 10 and Windows 11 with the native MSVC build.
- [ ] Portable EXE starts without a console; tray icon is visible in light and dark themes.
- [ ] Hide AutoTyper, run typing to completion, and verify tray items unlock without first showing the settings window.
- [ ] While typing, select Settings / Status: it opens Preferences, stops typing safely, and enables controls after cleanup.
- [ ] Leave the tray popup open as a run completes, then click Settings: the command still dispatches despite the intervening menu rebuild.
- [ ] Stop via the hotkey while hidden: the worker reply is consumed and the tray returns to Idle.
- [ ] Launch/exit supported apps with AutoTyper hidden: the target menu still refreshes.
- [ ] Worker completion while hidden does not show/focus the settings window on a successful run.
- [ ] Native hidden-window wake regression test and headless preference-rendering test pass in CI.
- [ ] Non-elevated targets work; elevated targets fail without continuing to inject input.
- [ ] Screen overlay handles leftward/upward drags, Escape, right-click, and tiny selections.
- [ ] Selection works across monitors, negative desktop coordinates, and mixed-DPI displays.
- [ ] Overlay disappears completely before the screenshot is recognized.
- [ ] OCR works with an installed language and reports a useful error when OCR language support is absent.
- [ ] Large OCR regions fail clearly without changing the clipboard.
- [ ] Multi-line text has line breaks; blank/protected content produces no clipboard update.

## Distribution

- [ ] Run native GitHub Actions jobs; download and launch each artifact on a clean machine.
- [ ] Verify checksums and both architectures in the macOS universal binary.
- [ ] Before public release, configure Developer ID signing/notarization and Windows signing; unsigned/ad-hoc builds can trigger OS security warnings.
