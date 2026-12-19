use crate::platform::{self, Target, TargetCandidate};
use anyhow::{Context, Result};
use directories::ProjectDirs;
use eframe::egui::{self, ViewportCommand};
use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use typer::core::{prepare_text, Settings};
use typer::permissions::PermissionStatus;

mod view;
mod wake;

struct Pending {
    target: Target,
    text: String,
}
#[derive(Clone, Copy, PartialEq)]
enum Work {
    Preparing,
    Typing,
    Capturing,
}
enum State {
    Idle,
    Preview(Pending),
    Working(Work),
}
#[derive(Clone)]
enum Destination {
    Candidate(TargetCandidate),
    Bound(Target),
}
#[derive(Clone)]
enum Action {
    Type(Destination),
    Copy,
    Settings,
    #[cfg(target_os = "macos")]
    OpenPrivacy(bool),
    #[cfg(target_os = "macos")]
    RefreshPermissions,
    PreviewToggle,
    ReturnToggle,
    Cancel,
    Quit,
}
enum Reply {
    Prepared(Result<Pending>),
    Typed(Result<()>),
    Captured(Result<Option<String>>),
}
#[derive(Clone, Copy)]
enum Shortcut {
    Type,
    Copy,
    Cancel,
}
enum Input {
    Menu(MenuId),
    Hotkey(GlobalHotKeyEvent),
}

pub struct App {
    settings: Settings,
    settings_path: PathBuf,
    permissions: PermissionStatus,
    page: view::Page,
    logo: egui::TextureHandle,
    wake: wake::WakeGuard,
    state: State,
    status: String,
    visible: bool,
    quitting: bool,
    targets: Vec<TargetCandidate>,
    refreshed: Instant,
    tray: TrayIcon,
    menu_actions: Vec<(MenuId, Action)>,
    _hotkeys: GlobalHotKeyManager,
    hotkey_actions: Vec<(u32, Shortcut)>,
    input: mpsc::Receiver<Input>,
    clipboard: arboard::Clipboard,
    cancel: Arc<AtomicBool>,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        view::configure(&cc.egui_ctx);
        let wake = wake::WakeGuard::new(cc)?;
        let logo_image = image::load_from_memory(include_bytes!("../assets/app.png"))?
            .resize(96, 96, image::imageops::FilterType::Lanczos3)
            .into_rgba8();
        let logo = cc.egui_ctx.load_texture(
            "app-logo",
            egui::ColorImage::from_rgba_unmultiplied(
                [logo_image.width() as usize, logo_image.height() as usize],
                &logo_image,
            ),
            egui::TextureOptions::LINEAR,
        );
        let settings_path = ProjectDirs::from("", "siryani", "AutoTyper")
            .context("Could not find the user configuration directory")?
            .config_dir()
            .join("settings.json");
        let (settings, mut status) = match std::fs::read(&settings_path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(settings) => (settings, String::new()),
                Err(error) => (
                    Settings::default(),
                    format!("Could not read settings: {error}. Defaults are in use."),
                ),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                (Settings::default(), String::new())
            }
            Err(error) => (
                Settings::default(),
                format!("Could not open settings: {error}"),
            ),
        };
        #[cfg(target_os = "macos")]
        let icon_bytes = include_bytes!("../assets/tray.png").as_slice();
        #[cfg(target_os = "windows")]
        let icon_bytes = include_bytes!("../assets/app.png").as_slice();
        let image = image::load_from_memory(icon_bytes)?
            .resize(32, 32, image::imageops::FilterType::Lanczos3)
            .into_rgba8();
        let (width, height) = image.dimensions();
        let icon = Icon::from_rgba(image.into_raw(), width, height)?;
        let tray = TrayIconBuilder::new()
            .with_icon(icon)
            .with_icon_as_template(true)
            .with_tooltip("AutoTyper — Ctrl+Alt+V to type; Ctrl+Alt+Escape to stop")
            .with_menu(Box::new(Menu::new()))
            .build()?;
        // Wake the event loop explicitly: tray/hotkey events must work with a hidden window.
        let (input_tx, input) = mpsc::channel();
        let menu_tx = input_tx.clone();
        let menu_wake = wake.handle();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = menu_tx.send(Input::Menu(event.id));
            menu_wake.notify();
        }));
        let hotkey_wake = wake.handle();
        let cancel = Arc::new(AtomicBool::new(false));
        let hotkey_cancel = cancel.clone();
        let stop_id = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Escape).id();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            // Stop the worker immediately, even before the next UI frame.
            if event.id == stop_id && event.state == HotKeyState::Pressed {
                hotkey_cancel.store(true, Ordering::Relaxed);
            }
            let _ = input_tx.send(Input::Hotkey(event));
            hotkey_wake.notify();
        }));
        let hotkeys = GlobalHotKeyManager::new()?;
        let mut hotkey_actions = Vec::new();
        for (code, action) in [
            (Code::KeyV, Shortcut::Type),
            (Code::KeyC, Shortcut::Copy),
            (Code::Escape, Shortcut::Cancel),
        ] {
            let hotkey = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), code);
            match hotkeys.register(hotkey) {
                Ok(()) => hotkey_actions.push((hotkey.id(), action)),
                Err(error) => {
                    status.push_str(&format!("\nCould not register {code:?}: {error}. Check shortcut conflicts and macOS Accessibility permission, then restart."));
                }
            }
        }
        let permissions = platform::permission_status();
        cc.egui_ctx
            .send_viewport_cmd(ViewportCommand::Visible(false));
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            settings,
            settings_path,
            permissions,
            page: view::Page::Preferences,
            logo,
            wake,
            state: State::Idle,
            status,
            visible: false,
            quitting: false,
            targets: platform::targets(),
            refreshed: Instant::now(),
            tray,
            menu_actions: Vec::new(),
            _hotkeys: hotkeys,
            hotkey_actions,
            input,
            clipboard: arboard::Clipboard::new()?,
            cancel,
            tx,
            rx,
        };
        app.rebuild_menu()?;
        Ok(app)
    }

    fn rebuild_menu(&mut self) -> Result<()> {
        let menu = Menu::new();
        let busy = !matches!(self.state, State::Idle);
        let mut actions = Vec::new();
        #[cfg(target_os = "macos")]
        let mut warning_indices = Vec::new();
        #[cfg(target_os = "macos")]
        {
            for (granted, id, label, screen) in [
                (
                    self.permissions.accessibility,
                    "typer.permission.accessibility",
                    "Accessibility required — Open Settings",
                    false,
                ),
                (
                    self.permissions.screen_recording,
                    "typer.permission.screen",
                    "Screen Recording required for OCR — Open Settings",
                    true,
                ),
            ] {
                if !granted {
                    warning_indices.push(menu.items().len());
                    let item = MenuItem::with_id(id, label, true, None);
                    actions.push((item.id().clone(), Action::OpenPrivacy(screen)));
                    menu.append(&item)?;
                }
            }
            if !warning_indices.is_empty() {
                menu.append(&PredefinedMenuItem::separator())?;
            }
        }
        let info = MenuItem::new("AutoTyper · Ctrl+Alt+V to type", false, None);
        menu.append(&info)?;
        let copy = MenuItem::with_id("typer.copy", "Copy from Screen · Ctrl+Alt+C", !busy, None);
        actions.push((copy.id().clone(), Action::Copy));
        menu.append(&copy)?;
        menu.append(&PredefinedMenuItem::separator())?;
        for target in &self.targets {
            let item = MenuItem::with_id(
                format!(
                    "typer.target.{}.{}.{}",
                    target.pid, target.window, target.identity
                ),
                &target.name,
                !busy,
                None,
            );
            actions.push((
                item.id().clone(),
                Action::Type(Destination::Candidate(target.clone())),
            ));
            menu.append(&item)?;
        }
        if self.targets.is_empty() {
            let message = if cfg!(target_os = "macos") {
                "No supported applications running"
            } else {
                "No supported target windows"
            };
            menu.append(&MenuItem::new(message, false, None))?;
        }
        menu.append(&PredefinedMenuItem::separator())?;
        let preview = CheckMenuItem::with_id(
            "typer.preview",
            "Preview before typing",
            !busy,
            self.settings.preview_before_typing,
            None,
        );
        actions.push((preview.id().clone(), Action::PreviewToggle));
        menu.append(&preview)?;
        let final_return = CheckMenuItem::with_id(
            "typer.final-return",
            "Remove final Return",
            !busy,
            self.settings.remove_final_return,
            None,
        );
        actions.push((final_return.id().clone(), Action::ReturnToggle));
        menu.append(&final_return)?;
        // Stable IDs matter: a native popup can still emit an event from its
        // previous menu after a worker completion has rebuilt the current menu.
        for (id, label, action, enabled) in [
            (
                "typer.settings",
                "Settings / Status",
                Action::Settings,
                true,
            ),
            #[cfg(target_os = "macos")]
            (
                "typer.permissions.refresh",
                "Check Permissions Again",
                Action::RefreshPermissions,
                true,
            ),
            (
                "typer.stop",
                "Stop typing · Ctrl+Alt+Escape",
                Action::Cancel,
                matches!(self.state, State::Working(Work::Preparing | Work::Typing)),
            ),
            (
                "typer.quit",
                "Quit",
                Action::Quit,
                !matches!(self.state, State::Working(_)),
            ),
        ] {
            let item = MenuItem::with_id(id, label, enabled, None);
            actions.push((item.id().clone(), action));
            menu.append(&item)?;
        }
        #[cfg(target_os = "macos")]
        platform::highlight_permission_warnings(&menu, &warning_indices);
        self.tray.set_menu(Some(Box::new(menu)));
        self.menu_actions = actions;
        Ok(())
    }

    fn save_settings(&mut self) {
        let result = (|| -> Result<()> {
            std::fs::create_dir_all(
                self.settings_path
                    .parent()
                    .context("Invalid settings path")?,
            )?;
            // No clipboard contents or screenshots are persisted in settings.
            std::fs::write(
                &self.settings_path,
                serde_json::to_vec_pretty(&self.settings)?,
            )?;
            Ok(())
        })();
        if let Err(error) = result {
            self.status = format!("Could not save settings: {error:#}");
        }
        self.refresh_menu();
    }
    fn refresh_menu(&mut self) {
        if let Err(error) = self.rebuild_menu() {
            self.status = format!("Could not update tray menu: {error:#}");
        }
    }
    fn show(&mut self, ctx: &egui::Context) {
        self.visible = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }
    fn hide(&mut self, ctx: &egui::Context) {
        self.visible = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }
    fn error(&mut self, ctx: &egui::Context, error: impl std::fmt::Display) {
        self.status = error.to_string();
        self.show(ctx);
    }
    fn prepare(&mut self, destination: Destination, ctx: &egui::Context) -> Result<()> {
        if !matches!(self.state, State::Idle) {
            anyhow::bail!("Another operation is already in progress");
        }
        platform::permissions()?;
        let raw = self
            .clipboard
            .get_text()
            .context("The clipboard does not contain text")?;
        let text = prepare_text(&raw, self.settings.remove_final_return);
        if text.is_empty() {
            anyhow::bail!("The clipboard is empty after removing the final Return");
        }
        self.cancel.store(false, Ordering::Relaxed);
        self.state = State::Working(Work::Preparing);
        let name = match &destination {
            Destination::Candidate(candidate) => &candidate.name,
            Destination::Bound(target) => &target.name,
        };
        self.status = format!("Preparing {name}…");
        self.hide(ctx);
        let tx = self.tx.clone();
        let cancel = self.cancel.clone();
        let wake = self.wake.handle();
        std::thread::spawn(move || {
            // Let the tray/our window close before capturing the target's focus.
            std::thread::sleep(Duration::from_millis(150));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let target = match destination {
                    Destination::Candidate(candidate) => {
                        platform::resolve_target(candidate, &cancel)?
                    }
                    Destination::Bound(target) => {
                        if !platform::is_focused(&target) {
                            anyhow::bail!("Target lost focus while preparing; try again");
                        }
                        target
                    }
                };
                if cancel.load(Ordering::Relaxed) {
                    anyhow::bail!("Target preparation cancelled");
                }
                Ok(Pending { target, text })
            }))
            .unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Target preparation failed unexpectedly. No text was typed."
                ))
            });
            let _ = tx.send(Reply::Prepared(result));
            wake.notify();
        });
        self.refresh_menu();
        Ok(())
    }
    fn start_typing(&mut self, pending: Pending, ctx: &egui::Context) {
        // Only a new preparation resets cancellation; never lose a stop request
        // racing the worker reply or the preview confirmation.
        self.state = State::Working(Work::Typing);
        self.status = format!("Typing into {}…", pending.target.name);
        self.hide(ctx);
        let tx = self.tx.clone();
        let cancel = self.cancel.clone();
        let delay = self.settings.character_delay_ms;
        let wake = self.wake.handle();
        std::thread::spawn(move || {
            // Allow the preview or tray menu to disappear before activating the target.
            std::thread::sleep(Duration::from_millis(250));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                platform::type_into(pending.target, pending.text, delay, cancel)
            }))
            .unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Typing worker failed unexpectedly; key cleanup was attempted."
                ))
            });
            let _ = tx.send(Reply::Typed(result));
            wake.notify();
        });
        self.refresh_menu();
    }
    fn start_capture(&mut self, ctx: &egui::Context) -> Result<()> {
        if !matches!(self.state, State::Idle) {
            anyhow::bail!("Another operation is already in progress");
        }
        self.state = State::Working(Work::Capturing);
        self.status = "Drag a rectangle around text. Escape cancels.".into();
        self.hide(ctx);
        let tx = self.tx.clone();
        let wake = self.wake.handle();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            let result = std::panic::catch_unwind(platform::copy_screen).unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Screen OCR worker failed unexpectedly. Clipboard unchanged."
                ))
            });
            let _ = tx.send(Reply::Captured(result));
            wake.notify();
        });
        self.refresh_menu();
        Ok(())
    }
    fn action(&mut self, action: Action, ctx: &egui::Context) {
        let result = match action {
            Action::Type(destination) => self.prepare(destination, ctx),
            Action::Copy => self.start_capture(ctx),
            Action::Settings => {
                self.page = view::Page::Preferences;
                if matches!(self.state, State::Preview(_)) {
                    self.state = State::Idle;
                    self.status = "Preview cancelled. No text was typed.".into();
                    self.refresh_menu();
                }
                // Opening our window changes focus. Stop first, and let the worker
                // release owned keys before its completion re-enables controls.
                if matches!(self.state, State::Working(Work::Preparing | Work::Typing)) {
                    self.cancel.store(true, Ordering::Relaxed);
                }
                self.show(ctx);
                Ok(())
            }
            #[cfg(target_os = "macos")]
            Action::OpenPrivacy(screen_recording) => {
                platform::open_privacy_settings(screen_recording)
            }
            #[cfg(target_os = "macos")]
            Action::RefreshPermissions => {
                self.permissions = platform::permission_status();
                self.refresh_menu();
                Ok(())
            }
            Action::PreviewToggle => {
                if matches!(self.state, State::Idle) {
                    self.settings.preview_before_typing = !self.settings.preview_before_typing;
                    self.save_settings();
                }
                Ok(())
            }
            Action::ReturnToggle => {
                if matches!(self.state, State::Idle) {
                    self.settings.remove_final_return = !self.settings.remove_final_return;
                    self.save_settings();
                }
                Ok(())
            }
            Action::Cancel => {
                self.cancel.store(true, Ordering::Relaxed);
                if matches!(self.state, State::Preview(_)) {
                    self.state = State::Idle;
                    self.hide(ctx);
                    self.refresh_menu();
                }
                Ok(())
            }
            Action::Quit => {
                if !matches!(self.state, State::Working(_)) {
                    self.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Ok(())
            }
        };
        if let Err(error) = result {
            self.error(ctx, format!("{error:#}"));
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(input) = self.input.try_recv() {
            match input {
                Input::Menu(id) => {
                    if let Some((_, action)) =
                        self.menu_actions.iter().find(|(item_id, _)| *item_id == id)
                    {
                        self.action(action.clone(), ctx);
                    }
                }
                Input::Hotkey(event) if event.state == HotKeyState::Pressed => {
                    let shortcut = self
                        .hotkey_actions
                        .iter()
                        .find(|(id, _)| *id == event.id)
                        .map(|(_, shortcut)| *shortcut);
                    match shortcut {
                        Some(Shortcut::Type) if matches!(self.state, State::Idle) => {
                            // Pin the exact hotkey window before any asynchronous work:
                            // never retarget a later window, even with preview disabled.
                            match platform::active_target() {
                                Ok(Some(target)) => {
                                    self.action(Action::Type(Destination::Bound(target)), ctx)
                                }
                                Ok(None) => self.status =
                                    "Focus a supported target window before pressing Ctrl+Alt+V."
                                        .into(),
                                Err(error) => self.error(ctx, format!("{error:#}")),
                            }
                        }
                        Some(Shortcut::Copy) if matches!(self.state, State::Idle) => {
                            self.action(Action::Copy, ctx)
                        }
                        Some(Shortcut::Cancel) => self.action(Action::Cancel, ctx),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        while let Ok(reply) = self.rx.try_recv() {
            self.state = State::Idle;
            match reply {
                Reply::Prepared(Ok(pending)) => {
                    if self.cancel.load(Ordering::Relaxed) {
                        self.status = "Target preparation cancelled. No text was typed.".into();
                    } else if self.settings.preview_before_typing {
                        self.state = State::Preview(pending);
                        self.show(ctx);
                    } else {
                        self.start_typing(pending, ctx);
                    }
                }
                Reply::Prepared(Err(error)) => self.error(ctx, format!("{error:#}")),
                Reply::Typed(Ok(())) => self.status = "Typing complete.".into(),
                Reply::Typed(Err(error)) => self.error(ctx, format!("{error:#}")),
                Reply::Captured(Ok(Some(text))) => match self.clipboard.set_text(text) {
                    Ok(()) => self.status = "Recognized text copied to the clipboard.".into(),
                    Err(error) => {
                        self.error(ctx, format!("Could not update the clipboard: {error}"))
                    }
                },
                Reply::Captured(Ok(None)) => {
                    self.status = "Screen selection cancelled. Clipboard unchanged.".into()
                }
                Reply::Captured(Err(error)) => self.error(ctx, format!("{error:#}")),
            }
            let _ = self
                .tray
                .set_tooltip(Some(&format!("AutoTyper — {}", self.status)));
            self.refresh_menu();
        }
        if self.refreshed.elapsed() >= Duration::from_secs(2) {
            self.refreshed = Instant::now();
            let permissions = platform::permission_status();
            let permissions_changed = permissions != self.permissions;
            self.permissions = permissions;
            let targets = platform::targets();
            if targets != self.targets || permissions_changed {
                self.targets = targets;
                self.refresh_menu();
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        ctx.request_repaint_after(if self.visible {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(2)
        });
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if matches!(self.state, State::Preview(_)) {
                self.state = State::Idle;
                self.refresh_menu();
            }
            self.hide(ctx);
        }
        if !self.visible {
            // eframe initially reveals the root after its first paint. Reissue
            // our tray-only visibility so startup never leaves Settings open.
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            return;
        }
        self.render(ctx);
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
