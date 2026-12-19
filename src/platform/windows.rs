use super::{Target, TargetCandidate};
use anyhow::{bail, Context, Result};
use std::{
    mem::size_of,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use typer::core::{Key, Keyboard};
use typer::targets::allowed_application;
use windows::{
    core::{w, BOOL, PWSTR},
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::{
        Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::*,
            WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

pub fn permission_status() -> typer::permissions::PermissionStatus {
    // Win32 input/capture do not use macOS-style privacy grants. UIPI and OCR
    // language availability are still checked/reported by the relevant operation.
    typer::permissions::PermissionStatus {
        accessibility: true,
        screen_recording: true,
    }
}

pub fn permissions() -> Result<()> {
    Ok(())
}

unsafe fn window_target(hwnd: HWND) -> Option<TargetCandidate> {
    if !IsWindowVisible(hwnd).as_bool()
        || GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.0.is_null())
    {
        return None;
    }
    let mut title = [0u16; 1024];
    let length = GetWindowTextW(hwnd, &mut title);
    if length <= 0 {
        return None;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut path = vec![0u16; 32768];
    let mut length = path.len() as u32;
    let queried = QueryFullProcessImageNameW(
        process,
        PROCESS_NAME_WIN32,
        PWSTR(path.as_mut_ptr()),
        &mut length,
    );
    let _ = CloseHandle(process);
    queried.ok()?;
    let path = String::from_utf16_lossy(&path[..length as usize]);
    let identity = path.rsplit('\\').next()?;
    if !allowed_application(identity) {
        return None;
    }
    let title_len = title.iter().position(|c| *c == 0).unwrap_or(title.len());
    Some(TargetCandidate {
        window: hwnd.0 as u64,
        pid,
        identity: identity.to_owned(),
        name: format!(
            "{} — {}",
            identity.trim_end_matches(".exe"),
            String::from_utf16_lossy(&title[..title_len])
        ),
    })
}
unsafe extern "system" fn enumerate(hwnd: HWND, param: LPARAM) -> BOOL {
    if let Some(target) = window_target(hwnd) {
        (*(param.0 as *mut Vec<TargetCandidate>)).push(target);
    }
    true.into()
}
pub fn targets() -> Vec<TargetCandidate> {
    let mut targets: Vec<TargetCandidate> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enumerate), LPARAM(&mut targets as *mut _ as isize));
    }
    targets.sort_by(|a, b| a.name.cmp(&b.name));
    targets
}
pub fn active_target() -> Result<Option<Target>> {
    let Some(candidate) = (unsafe { window_target(GetForegroundWindow()) }) else {
        return Ok(None);
    };
    let target = resolve_target(candidate, &AtomicBool::new(false))?;
    if !is_focused(&target) {
        bail!("Target lost focus while reading the hotkey window; try again");
    }
    Ok(Some(target))
}
pub fn resolve_target(candidate: TargetCandidate, cancel: &AtomicBool) -> Result<Target> {
    if cancel.load(Ordering::Relaxed) {
        bail!("Target preparation cancelled");
    }
    let current = unsafe { window_target(HWND(candidate.window as *mut _)) }
        .context("The target window has closed or is no longer supported")?;
    if current.pid != candidate.pid || !current.identity.eq_ignore_ascii_case(&candidate.identity) {
        bail!("The target process has changed; select it again");
    }
    Ok(Target {
        window: current.window,
        pid: current.pid,
        name: current.name,
    })
}
pub fn is_focused(target: &Target) -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        hwnd.0 as u64 == target.window && pid == target.pid
    }
}
pub fn activate(target: &Target) -> Result<()> {
    unsafe {
        let hwnd = HWND(target.window as *mut _);
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != target.pid || !IsWindow(Some(hwnd)).as_bool() {
            bail!("The target window has closed");
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        if !SetForegroundWindow(hwnd).as_bool() {
            bail!("Windows refused to focus the target. Focus it manually and use Ctrl+Alt+V.");
        }
    }
    Ok(())
}

pub struct NativeKeyboard {
    target: Target,
    cancel: Arc<AtomicBool>,
}
impl NativeKeyboard {
    pub fn new(target: Target, cancel: Arc<AtomicBool>) -> Result<Self> {
        Ok(Self { target, cancel })
    }
}
const SCANS: [u16; 53] = [
    0x1e, 0x30, 0x2e, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19,
    0x10, 0x13, 0x1f, 0x14, 0x16, 0x2f, 0x11, 0x2d, 0x15, 0x2c, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
    0x08, 0x09, 0x0a, 0x0b, 0x1c, 0x01, 0x0e, 0x0f, 0x39, 0x0c, 0x0d, 0x1a, 0x1b, 0x2b, 0x56, 0x27,
    0x28, 0x29, 0x33, 0x34, 0x35,
];
impl Keyboard for NativeKeyboard {
    fn send(&mut self, key: Key, down: bool) -> Result<()> {
        let mut flags = if down {
            KEYBD_EVENT_FLAGS(0)
        } else {
            KEYEVENTF_KEYUP
        };
        let codes = match key {
            Key::Physical(0xe1) => {
                flags |= KEYEVENTF_SCANCODE;
                vec![0x2a]
            }
            Key::Physical(hid @ 4..=56) => {
                flags |= KEYEVENTF_SCANCODE;
                vec![SCANS[(hid - 4) as usize]]
            }
            Key::Physical(_) => bail!("Unsupported physical key"),
            Key::Unicode(c) => {
                flags |= KEYEVENTF_UNICODE;
                c.encode_utf16(&mut [0; 2]).to_vec()
            }
        };
        let inputs: Vec<_> = codes
            .into_iter()
            .map(|scan| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: scan,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            })
            .collect();
        if unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) } != inputs.len() as u32 {
            bail!("Windows rejected keyboard input. Elevated targets cannot be controlled by a non-elevated AutoTyper.");
        }
        Ok(())
    }
    fn should_continue(&self) -> bool {
        !self.cancel.load(Ordering::Relaxed) && is_focused(&self.target)
    }
    fn modifiers_released(&self) -> bool {
        [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
            .into_iter()
            .all(|key| unsafe { GetAsyncKeyState(key.0 as i32) } >= 0)
    }
}

#[derive(Default)]
struct Selection {
    start: Option<POINT>,
    end: Option<POINT>,
    origin: POINT,
    accepted: bool,
}
unsafe extern "system" fn selection_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Selection;
    if state.is_null() {
        return DefWindowProcW(hwnd, message, wp, lp);
    }
    let state = &mut *state;
    match message {
        WM_LBUTTONDOWN => {
            let mut point = POINT::default();
            if GetCursorPos(&mut point).is_ok() {
                state.start = Some(point);
                state.end = Some(point);
                SetCapture(hwnd);
            }
        }
        WM_MOUSEMOVE => {
            if state.start.is_some() {
                let mut point = POINT::default();
                if GetCursorPos(&mut point).is_ok() {
                    state.end = Some(point);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
        }
        WM_LBUTTONUP => {
            let mut point = POINT::default();
            if state.start.is_some() && GetCursorPos(&mut point).is_ok() {
                state.end = Some(point);
                state.accepted = true;
            }
            let _ = ReleaseCapture();
            let _ = DestroyWindow(hwnd);
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
            let _ = DestroyWindow(hwnd);
        }
        WM_RBUTTONDOWN | WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
        }
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            let _ = FillRect(dc, &paint.rcPaint, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            if let (Some(a), Some(b)) = (state.start, state.end) {
                let rect = RECT {
                    left: a.x.min(b.x) - state.origin.x,
                    top: a.y.min(b.y) - state.origin.y,
                    right: a.x.max(b.x) - state.origin.x,
                    bottom: a.y.max(b.y) - state.origin.y,
                };
                let _ = FrameRect(dc, &rect, HBRUSH(GetStockObject(WHITE_BRUSH).0));
            }
            let _ = EndPaint(hwnd, &paint);
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, message, wp, lp),
    }
    LRESULT(0)
}

fn select_region() -> Result<Option<RECT>> {
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("AutoTyperScreenSelection");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(selection_proc),
            hInstance: instance,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_CROSS)?,
            ..Default::default()
        };
        // Each capture runs on its own thread; unregister before that thread exits.
        if RegisterClassW(&wc) == 0 {
            bail!("Could not register screen selector");
        }
        struct Class(HINSTANCE);
        impl Drop for Class {
            fn drop(&mut self) {
                unsafe {
                    let _ = UnregisterClassW(w!("AutoTyperScreenSelection"), Some(self.0));
                }
            }
        }
        let _class = Class(instance);
        let origin = POINT {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
        };
        let mut selection = Box::new(Selection {
            origin,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            class,
            w!("Drag to copy text; Escape to cancel"),
            WS_POPUP,
            origin.x,
            origin.y,
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
            None,
            None,
            Some(instance),
            Some((&mut *selection as *mut Selection).cast()),
        )?;
        struct Window(HWND);
        impl Drop for Window {
            fn drop(&mut self) {
                unsafe {
                    if IsWindow(Some(self.0)).as_bool() {
                        let _ = DestroyWindow(self.0);
                    }
                }
            }
        }
        let _window = Window(hwnd);
        SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 85, LWA_ALPHA)?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        if !SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() != hwnd {
            bail!("Windows could not focus screen selection. Try again using Ctrl+Alt+C.");
        }
        let mut message = MSG::default();
        loop {
            let status = GetMessageW(&mut message, None, 0, 0).0;
            if status == -1 {
                bail!("Screen selection message loop failed");
            }
            if status == 0 {
                break;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if !selection.accepted {
            return Ok(None);
        }
        let (Some(a), Some(b)) = (selection.start, selection.end) else {
            return Ok(None);
        };
        let rect = RECT {
            left: a.x.min(b.x),
            top: a.y.min(b.y),
            right: a.x.max(b.x),
            bottom: a.y.max(b.y),
        };
        if rect.right - rect.left < 2 || rect.bottom - rect.top < 2 {
            return Ok(None);
        }
        Ok(Some(rect))
    }
}

fn capture(rect: RECT) -> Result<(Vec<u8>, i32, i32)> {
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    // Bound allocations even on very large virtual desktops.
    if width <= 0 || height <= 0 || width as u64 * height as u64 > 100_000_000 {
        bail!("Selected region is too large");
    }
    unsafe {
        let screen = GetDC(None);
        if screen.0.is_null() {
            bail!("Could not access screen");
        }
        struct Screen(HDC);
        impl Drop for Screen {
            fn drop(&mut self) {
                unsafe {
                    ReleaseDC(None, self.0);
                }
            }
        }
        let _screen = Screen(screen);
        let memory = CreateCompatibleDC(Some(screen));
        if memory.0.is_null() {
            bail!("Could not create capture context");
        }
        struct Memory(HDC);
        impl Drop for Memory {
            fn drop(&mut self) {
                unsafe {
                    let _ = DeleteDC(self.0);
                }
            }
        }
        let _memory = Memory(memory);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        if bitmap.0.is_null() {
            bail!("Could not allocate screenshot");
        }
        struct Bitmap(HBITMAP);
        impl Drop for Bitmap {
            fn drop(&mut self) {
                unsafe {
                    let _ = DeleteObject(self.0.into());
                }
            }
        }
        let _bitmap = Bitmap(bitmap);
        let old = SelectObject(memory, bitmap.into());
        let result = BitBlt(
            memory,
            0,
            0,
            width,
            height,
            Some(screen),
            rect.left,
            rect.top,
            SRCCOPY | CAPTUREBLT,
        );
        SelectObject(memory, old);
        result?;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bytes = vec![0u8; width as usize * height as usize * 4];
        if GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            Some(bytes.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        ) != height
        {
            bail!("Could not read screenshot pixels");
        }
        Ok((bytes, width, height))
    }
}

pub fn copy_screen() -> Result<Option<String>> {
    let Some(rect) = select_region()? else {
        return Ok(None);
    };
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                RoUninitialize();
            }
        }
    }
    let _apartment = Apartment;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().context("Windows OCR is unavailable. Install an OCR language in Windows Settings → Time & language → Language & region")?;
    let max = OcrEngine::MaxImageDimension()? as i32;
    if width > max || height > max {
        bail!("Select a smaller area: Windows OCR supports at most {max} pixels per side");
    }
    // Check OCR bounds before allocating the screenshot, and allow the compositor
    // to remove the selection overlay before reading pixels.
    std::thread::sleep(Duration::from_millis(180));
    let (bytes, width, height) = capture(rect)?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(&bytes)?;
    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        width,
        height,
        BitmapAlphaMode::Ignore,
    )?;
    let result = engine.RecognizeAsync(&bitmap)?.get()?;
    let text = result
        .Lines()?
        .into_iter()
        .map(|line| line.Text().map(|t| t.to_string_lossy()))
        .collect::<windows::core::Result<Vec<_>>>()?
        .join("\n");
    let text = text.trim().to_owned();
    if text.is_empty() {
        bail!("No text found. Try a larger or clearer selection. The clipboard has not changed.");
    }
    Ok(Some(text))
}
