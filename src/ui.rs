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
        let ctx = cc.egui_ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = menu_tx.send(Input::Menu(event.id));
            ctx.request_repaint();
        }));
        let ctx = cc.egui_ctx.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let hotkey_cancel = cancel.clone();
        let stop_id = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Escape).id();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            // Stop the worker immediately, even before the next UI frame.
            if event.id == stop_id && event.state == HotKeyState::Pressed {
                hotkey_cancel.store(true, Ordering::Relaxed);
            }
            let _ = input_tx.send(Input::Hotkey(event));
            ctx.request_repaint();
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
        if let Err(error) = platform::permissions() {
            status.push_str(&format!("\n{error}"));
        }
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            settings,
            settings_path,
            state: State::Idle,
            status,
            visible: true,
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
        let info = MenuItem::new("AutoTyper · Ctrl+Alt+V to type", false, None);
        menu.append(&info)?;
        let copy = MenuItem::new("Copy from Screen · Ctrl+Alt+C", !busy, None);
        actions.push((copy.id().clone(), Action::Copy));
        menu.append(&copy)?;
        menu.append(&PredefinedMenuItem::separator())?;
        for target in &self.targets {
            let item = MenuItem::new(&target.name, !busy, None);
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
        let preview = CheckMenuItem::new(
            "Preview before typing",
            !busy,
            self.settings.preview_before_typing,
            None,
        );
        actions.push((preview.id().clone(), Action::PreviewToggle));
        menu.append(&preview)?;
        let final_return = CheckMenuItem::new(
            "Remove final Return",
            !busy,
            self.settings.remove_final_return,
            None,
        );
        actions.push((final_return.id().clone(), Action::ReturnToggle));
        menu.append(&final_return)?;
        for (label, action, enabled) in [
            ("Settings / Status", Action::Settings, true),
            (
                "Stop typing · Ctrl+Alt+Escape",
                Action::Cancel,
                matches!(self.state, State::Working(Work::Preparing | Work::Typing)),
            ),
            (
                "Quit",
                Action::Quit,
                !matches!(self.state, State::Working(_)),
            ),
        ] {
            let item = MenuItem::new(label, enabled, None);
            actions.push((item.id().clone(), action));
            menu.append(&item)?;
        }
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
        let ctx = ctx.clone();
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
            ctx.request_repaint();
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
        let ctx = ctx.clone();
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
            ctx.request_repaint();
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
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            let result = std::panic::catch_unwind(platform::copy_screen).unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Screen OCR worker failed unexpectedly. Clipboard unchanged."
                ))
            });
            let _ = tx.send(Reply::Captured(result));
            ctx.request_repaint();
        });
        self.refresh_menu();
        Ok(())
    }
    fn action(&mut self, action: Action, ctx: &egui::Context) {
        let result = match action {
            Action::Type(destination) => self.prepare(destination, ctx),
            Action::Copy => self.start_capture(ctx),
            Action::Settings => {
                self.show(ctx);
                Ok(())
            }
            #[cfg(target_os = "macos")]
            Action::OpenPrivacy(screen_recording) => {
                platform::open_privacy_settings(screen_recording)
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
            let targets = platform::targets();
            if targets != self.targets {
                self.targets = targets;
                self.refresh_menu();
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        ctx.request_repaint_after(Duration::from_millis(100));
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if matches!(self.state, State::Preview(_)) {
                self.state = State::Idle;
                self.refresh_menu();
            }
            self.hide(ctx);
        }
        if !self.visible {
            return;
        }
        let mut confirm = false;
        let mut cancel = false;
        let mut action = None;
        let mut settings_changed = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            if let State::Preview(pending) = &self.state {
                ui.heading("Confirm AutoType");
                ui.label(format!("Target: {}", pending.target.name));
                ui.label(format!("{} characters. Review carefully: text is sent as keystrokes, including Returns.", pending.text.chars().count()));
                ui.add_space(8.0);
                egui::ScrollArea::both().max_height((ui.available_height()-60.0).max(100.0)).show(ui, |ui| {
                    let mut readonly = pending.text.as_str();
                    ui.add(egui::TextEdit::multiline(&mut readonly).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
                });
                ui.separator();
                ui.horizontal(|ui| { confirm = ui.button("Type Text").clicked(); cancel = ui.button("Cancel").clicked(); });
                cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
            } else {
                ui.heading("AutoTyper");
                ui.label("Clipboard → physical keystrokes, with on-device screen OCR.");
                ui.label("Ctrl+Alt+V: type · Ctrl+Alt+C: copy screen · Ctrl+Alt+Escape: stop");
                ui.small("On macOS, Alt is Option. Use English (US) on the remote computer.");
                ui.separator();
                if !self.status.is_empty() { ui.label(&self.status); ui.separator(); }
                ui.add_enabled_ui(matches!(self.state, State::Idle), |ui| {
                    settings_changed |= ui.checkbox(&mut self.settings.preview_before_typing, "Preview before typing").changed();
                    settings_changed |= ui.checkbox(&mut self.settings.remove_final_return, "Remove exactly one final Return").changed();
                    settings_changed |= ui.add(egui::Slider::new(&mut self.settings.character_delay_ms, 1..=1000).text("Extra delay per character (ms)")).changed();
                    if ui.button("Copy from Screen").clicked() { action = Some(Action::Copy); }
                    ui.separator();
                    ui.label(if cfg!(target_os = "macos") { "Choose a target application:" } else { "Choose a target window:" });
                    egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                        for target in &self.targets { if ui.button(&target.name).clicked() { action = Some(Action::Type(Destination::Candidate(target.clone()))); } }
                        if self.targets.is_empty() { ui.label("Open VS Code, Cursor, Zoom, Teams, or Webex."); }
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if matches!(self.state, State::Working(Work::Preparing | Work::Typing)) && ui.button("Stop").clicked() { action = Some(Action::Cancel); }
                    if ui.button("Hide to tray").clicked() { self.hide(ctx); }
                    if ui.add_enabled(!matches!(self.state, State::Working(_)), egui::Button::new("Quit")).clicked() { action = Some(Action::Quit); }
                });
                #[cfg(target_os = "macos")]
                {
                    ui.small("Allow Accessibility and Screen Recording in System Settings → Privacy & Security. Restart after granting permission.");
                    ui.horizontal(|ui| {
                        if ui.button("Accessibility Settings").clicked() { action = Some(Action::OpenPrivacy(false)); }
                        if ui.button("Screen Recording Settings").clicked() { action = Some(Action::OpenPrivacy(true)); }
                    });
                }
                #[cfg(target_os = "windows")]
                ui.small("Windows blocks injection into elevated apps. OCR requires an installed Windows OCR language.");
            }
        });
        if settings_changed {
            self.save_settings();
        }
        if confirm {
            if let State::Preview(pending) = std::mem::replace(&mut self.state, State::Idle) {
                self.start_typing(pending, ctx);
            }
        } else if cancel {
            self.action(Action::Cancel, ctx);
        }
        if let Some(action) = action {
            self.action(action, ctx);
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
