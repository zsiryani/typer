use anyhow::Result;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use typer::core::{self, Keyboard};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::*;

#[derive(Clone, Debug)]
pub struct Target {
    pub window: u64,
    #[cfg(target_os = "macos")]
    pub focus: Arc<FocusWindow>,
    pub pid: u32,
    pub name: String,
}

pub fn type_into(target: Target, text: String, delay: u64, cancel: Arc<AtomicBool>) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        anyhow::bail!("Typing cancelled");
    }
    activate(&target)?;
    // Focus activation is asynchronous. Never deliver keys until the exact window is active.
    for _ in 0..50 {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Typing cancelled");
        }
        if is_focused(&target) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let mut keyboard = NativeKeyboard::new(target, cancel)?;
    if !keyboard.should_continue() {
        anyhow::bail!("Could not focus the target window");
    }
    // Remote clients may need a little time to restore their keyboard focus.
    std::thread::sleep(std::time::Duration::from_millis(300));
    core::type_text(&mut keyboard, &text, delay)
}

pub fn allowed_application(identity: &str) -> bool {
    matches!(
        identity.to_ascii_lowercase().as_str(),
        "com.microsoft.vscode"
            | "com.microsoft.vscodeinsiders"
            | "com.todesktop.230313m09beyd92"
            | "us.zoom.xos"
            | "com.microsoft.teams2"
            | "com.microsoft.teams"
            | "com.cisco.webexmeetingsapp"
            | "code.exe"
            | "code - insiders.exe"
            | "cursor.exe"
            | "zoom.exe"
            | "ms-teams.exe"
            | "teams.exe"
            | "webex.exe"
            | "ciscocollabhost.exe"
    )
}
