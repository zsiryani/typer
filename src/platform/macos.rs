use super::{allowed_application, Target};
use anyhow::{anyhow, bail, Context, Result};
use objc2::{rc::autoreleasepool, AnyThread, ClassType};
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use typer::core::{Key, Keyboard, SHIFT};

type CF = *const c_void;
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> CF;
    fn AXUIElementCopyAttributeValue(element: CF, attribute: CF, value: *mut CF) -> i32;
    fn AXUIElementSetMessagingTimeout(element: CF, timeout: f32) -> i32;
    fn CGEventSourceCreate(state: i32) -> CF;
    fn CGEventCreateKeyboardEvent(source: CF, key: u16, down: bool) -> CF;
    fn CGEventSetFlags(event: CF, flags: u64);
    fn CGEventSetType(event: CF, kind: u32);
    fn CGEventKeyboardSetUnicodeString(event: CF, length: usize, units: *const u16);
    fn CGEventPost(tap: u32, event: CF);
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: CF);
    fn CFEqual(a: CF, b: CF) -> u8;
    fn CFHash(value: CF) -> usize;
}

pub fn permissions() -> Result<()> {
    if !unsafe { AXIsProcessTrusted() } {
        bail!("Allow AutoTyper in System Settings → Privacy & Security → Accessibility, then restart it. Global shortcuts and typing require this permission.");
    }
    Ok(())
}

pub fn open_privacy_settings(screen_recording: bool) -> Result<()> {
    let pane = if screen_recording {
        "Privacy_ScreenCapture"
    } else {
        "Privacy_Accessibility"
    };
    let url = NSURL::URLWithString(&NSString::from_str(&format!(
        "x-apple.systempreferences:com.apple.preference.security?{pane}"
    )))
    .ok_or_else(|| anyhow!("Could not create Settings URL"))?;
    if !NSWorkspace::sharedWorkspace().openURL(&url) {
        bail!("Could not open System Settings");
    }
    Ok(())
}

/// Retains an Accessibility window so equality checks include dialogs and other
/// windows in the same application, not just its top-level CoreGraphics window.
#[derive(Debug)]
pub struct FocusWindow(CF);
// AXUIElement is a retained, immutable CoreFoundation reference. Accessibility
// queries are supported off the main thread; no AppKit object is sent to workers.
unsafe impl Send for FocusWindow {}
unsafe impl Sync for FocusWindow {}
impl Drop for FocusWindow {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.0);
        }
    }
}
fn focused_window(pid: u32) -> Option<FocusWindow> {
    unsafe {
        let app = AXUIElementCreateApplication(pid as i32);
        if app.is_null() {
            return None;
        }
        AXUIElementSetMessagingTimeout(app, 0.1);
        let attribute = objc2_foundation::ns_string!("AXFocusedWindow");
        let mut window = std::ptr::null();
        let status =
            AXUIElementCopyAttributeValue(app, (attribute as *const NSString).cast(), &mut window);
        CFRelease(app);
        if status != 0 || window.is_null() {
            return None;
        }
        Some(FocusWindow(window))
    }
}
fn same_focused_window(target: &Target) -> bool {
    focused_window(target.pid)
        .is_some_and(|window| unsafe { CFEqual(window.0, target.focus.0) != 0 })
}
fn target(app: &NSRunningApplication) -> Option<Target> {
    let identity = app.bundleIdentifier()?.to_string();
    if !allowed_application(&identity) {
        return None;
    }
    let pid = app.processIdentifier() as u32;
    let focus = focused_window(pid)?;
    Some(Target {
        window: unsafe { CFHash(focus.0) } as u64,
        focus: Arc::new(focus),
        pid,
        name: app
            .localizedName()
            .map(|n| n.to_string())
            .unwrap_or(identity),
    })
}
pub fn targets() -> Vec<Target> {
    autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter_map(|app| target(&app))
            .collect()
    })
}
pub fn active_target() -> Option<Target> {
    autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .and_then(|app| target(&app))
    })
}
pub fn is_focused(target: &Target) -> bool {
    autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .is_some_and(|app| app.processIdentifier() as u32 == target.pid)
            && same_focused_window(target)
    })
}
pub fn activate(target: &Target) -> Result<()> {
    permissions()?;
    // Do not redirect a stale target to another window in the same process.
    if !same_focused_window(target) {
        bail!("Target window changed; select it again");
    }
    autoreleasepool(|_| {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(target.pid as i32)
            .ok_or_else(|| anyhow!("Target application has exited"))?;
        #[allow(deprecated)]
        if !app.activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps) {
            bail!("Could not activate target application");
        }
        Ok(())
    })
}

pub struct NativeKeyboard {
    target: Target,
    cancel: Arc<AtomicBool>,
    source: CF,
    shifted: bool,
}
impl NativeKeyboard {
    pub fn new(target: Target, cancel: Arc<AtomicBool>) -> Result<Self> {
        let source = unsafe { CGEventSourceCreate(-1) };
        if source.is_null() {
            bail!("Could not create keyboard event source");
        }
        Ok(Self {
            target,
            cancel,
            source,
            shifted: false,
        })
    }
}
impl Drop for NativeKeyboard {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.source);
        }
    }
}
// HID usages 4..=56: letters, digits, Return, Escape, Backspace, Tab, Space, punctuation.
const MAC_KEYS: [u16; 53] = [
    0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6,
    18, 19, 20, 21, 23, 22, 26, 28, 25, 29, 36, 53, 51, 48, 49, 27, 24, 33, 30, 42, 10, 41, 39, 50,
    43, 47, 44,
];
impl Keyboard for NativeKeyboard {
    fn send(&mut self, key: Key, down: bool) -> Result<()> {
        let code = match key {
            Key::Physical(0xe1) => 56,
            Key::Physical(hid @ 4..=56) => MAC_KEYS[(hid - 4) as usize],
            Key::Physical(_) => bail!("Unsupported physical key"),
            Key::Unicode(_) => 0,
        };
        unsafe {
            let event = CGEventCreateKeyboardEvent(self.source, code, down);
            if event.is_null() {
                bail!("Could not create keyboard event");
            }
            if key == SHIFT {
                self.shifted = down;
                CGEventSetType(event, 12);
            }
            CGEventSetFlags(event, if self.shifted { 1 << 17 } else { 0 });
            if let Key::Unicode(c) = key {
                let mut units = [0; 2];
                let units = c.encode_utf16(&mut units);
                CGEventKeyboardSetUnicodeString(event, units.len(), units.as_ptr());
            }
            CGEventPost(0, event);
            CFRelease(event);
        }
        Ok(())
    }
    fn should_continue(&self) -> bool {
        !self.cancel.load(Ordering::Relaxed) && is_focused(&self.target)
    }
    fn modifiers_released(&self) -> bool {
        [54, 55, 56, 60, 58, 61, 59, 62]
            .into_iter()
            .all(|key| !unsafe { CGEventSourceKeyState(1, key) })
    }
}

pub fn copy_screen() -> Result<Option<String>> {
    if !unsafe { CGPreflightScreenCaptureAccess() } {
        unsafe {
            CGRequestScreenCaptureAccess();
        }
        bail!("Allow AutoTyper in System Settings → Privacy & Security → Screen Recording, then restart it");
    }
    // A private, randomly named directory prevents temp-file symlink races and
    // is removed (including the image) on every exit path.
    let capture_dir = tempfile::Builder::new().prefix("typer-screen-").tempdir()?;
    let path = capture_dir.path().join("capture.png");
    let status = std::process::Command::new("/usr/sbin/screencapture")
        .args(["-i", "-s", "-x", "-t", "png"])
        .arg(&path)
        .status()
        .context("Starting system screen selection")?;
    if !path.exists() {
        return Ok(None);
    }
    if !status.success() {
        bail!("Screen capture failed");
    }
    autoreleasepool(|_| unsafe {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let handler = VNImageRequestHandler::initWithURL_options(
            VNImageRequestHandler::alloc(),
            &url,
            &NSDictionary::new(),
        );
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(true);
        request.setAutomaticallyDetectsLanguage(true);
        let requests = NSArray::<VNRequest>::from_slice(&[request.as_super()]);
        handler
            .performRequests_error(&requests)
            .map_err(|e| anyhow!("OCR: {e}"))?;
        let text = request
            .results()
            .map(|results| {
                results
                    .iter()
                    .filter_map(|observation| {
                        observation
                            .topCandidates(1)
                            .firstObject()
                            .map(|candidate| candidate.string().to_string())
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        let text = text.trim().to_owned();
        if text.is_empty() {
            bail!(
                "No text found. Try a larger or clearer selection. The clipboard has not changed."
            );
        }
        Ok(Some(text))
    })
}
