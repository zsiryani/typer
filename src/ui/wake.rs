//! Keep tray commands and worker completions flowing even with the UI hidden.
use anyhow::Result;
use eframe::egui;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

#[derive(Clone)]
pub(super) struct Wake {
    ctx: egui::Context,
    alive: Arc<AtomicBool>,
    #[cfg(target_os = "windows")]
    hwnd: isize,
}
impl Wake {
    pub(super) fn notify(&self) {
        if !self.alive.load(Ordering::Acquire) {
            return;
        }
        self.ctx.request_repaint();
        #[cfg(target_os = "windows")]
        unsafe {
            use windows::Win32::{
                Foundation::{HWND, LPARAM, WPARAM},
                UI::WindowsAndMessaging::{GetWindowThreadProcessId, PostMessageW, WM_PAINT},
            };
            let hwnd = HWND(self.hwnd as *mut _);
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            // Winit 0.30 uses RedrawWindow for request_redraw. Hidden Win32
            // windows need an explicit message to run eframe's update loop.
            // Post asynchronously: never call UI code re-entrantly or show/focus
            // the settings window just to deliver a worker completion.
            if pid == std::process::id() {
                let _ = PostMessageW(Some(hwnd), WM_PAINT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub(super) struct WakeGuard {
    wake: Wake,
    heartbeat: Option<std::thread::JoinHandle<()>>,
}
impl WakeGuard {
    pub(super) fn new(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        #[cfg(target_os = "windows")]
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle()?.as_raw() {
                RawWindowHandle::Win32(handle) => handle.hwnd.get(),
                _ => anyhow::bail!("AutoTyper could not access its Windows UI window"),
            }
        };
        let wake = Wake {
            ctx: cc.egui_ctx.clone(),
            alive: Arc::new(AtomicBool::new(true)),
            #[cfg(target_os = "windows")]
            hwnd,
        };
        #[cfg(target_os = "windows")]
        let heartbeat = {
            let wake = wake.clone();
            Some(std::thread::spawn(move || {
                while wake.alive.load(Ordering::Acquire) {
                    std::thread::park_timeout(std::time::Duration::from_millis(500));
                    wake.notify();
                }
            }))
        };
        #[cfg(not(target_os = "windows"))]
        let heartbeat = None;
        Ok(Self { wake, heartbeat })
    }
    pub(super) fn handle(&self) -> Wake {
        self.wake.clone()
    }
}
impl Drop for WakeGuard {
    fn drop(&mut self) {
        self.wake.alive.store(false, Ordering::Release);
        if let Some(thread) = self.heartbeat.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use windows::{
        core::w,
        Win32::{
            Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
            System::LibraryLoader::GetModuleHandleW,
            UI::WindowsAndMessaging::*,
        },
    };

    unsafe extern "system" fn test_window_proc(
        hwnd: HWND,
        message: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, message, wp, lp)
    }

    #[test]
    fn hidden_window_receives_wakeup_without_being_shown() {
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(None).unwrap().0);
            let class = w!("AutoTyperWakeTest");
            let wc = WNDCLASSW {
                hInstance: instance,
                lpszClassName: class,
                lpfnWndProc: Some(test_window_proc),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&wc), 0);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                w!("wake-test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                100,
                100,
                None,
                None,
                Some(instance),
                None,
            )
            .unwrap();
            struct Cleanup(HWND, HINSTANCE);
            impl Drop for Cleanup {
                fn drop(&mut self) {
                    unsafe {
                        let _ = DestroyWindow(self.0);
                        let _ = UnregisterClassW(w!("AutoTyperWakeTest"), Some(self.1));
                    }
                }
            }
            let _cleanup = Cleanup(hwnd, instance);
            assert!(!IsWindowVisible(hwnd).as_bool());
            let wake = Wake {
                ctx: egui::Context::default(),
                alive: Arc::new(AtomicBool::new(true)),
                hwnd: hwnd.0 as isize,
            };
            wake.notify();
            let mut message = MSG::default();
            assert!(
                PeekMessageW(&mut message, Some(hwnd), WM_PAINT, WM_PAINT, PM_REMOVE).as_bool()
            );
            assert!(!IsWindowVisible(hwnd).as_bool());
            // No callbacks/messages after shutdown, even if a worker retains a clone.
            wake.alive.store(false, Ordering::Release);
            wake.notify();
            assert!(
                !PeekMessageW(&mut message, Some(hwnd), WM_PAINT, WM_PAINT, PM_REMOVE).as_bool()
            );
        }
    }
}
