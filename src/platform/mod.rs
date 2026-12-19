use anyhow::Result;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use typer::core::{self, Keyboard};
pub use typer::targets::TargetCandidate;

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
    #[cfg(target_os = "windows")]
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
