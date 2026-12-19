use super::{Action, App, Destination, State, Work};
use eframe::egui::{
    self, Align, Color32, FontId, Frame, Layout, Margin, RichText, Stroke, TextStyle, Vec2,
};
use typer::core::Settings;

const BG: Color32 = Color32::from_rgb(12, 18, 30);
const SURFACE: Color32 = Color32::from_rgb(21, 31, 49);
const BORDER: Color32 = Color32::from_rgb(40, 54, 76);
const TEXT: Color32 = Color32::from_rgb(235, 241, 250);
const MUTED: Color32 = Color32::from_rgb(151, 167, 193);
const ACCENT: Color32 = Color32::from_rgb(102, 151, 255);
const SUCCESS: Color32 = Color32::from_rgb(77, 212, 178);
const DANGER: Color32 = Color32::from_rgb(255, 112, 124);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Preferences,
    Applications,
}

pub(super) fn configure(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = BG;
    visuals.override_text_color = Some(TEXT);
    visuals.window_corner_radius = 14.into();
    visuals.selection.bg_fill = Color32::from_rgb(43, 73, 125);
    visuals.selection.stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.noninteractive.bg_fill = SURFACE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, MUTED);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
    ] {
        widget.corner_radius = 8.into();
        widget.fg_stroke = Stroke::new(1.0_f32, TEXT);
        widget.bg_stroke = Stroke::new(1.0_f32, BORDER);
    }
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(31, 44, 65);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(43, 61, 88);
    visuals.widgets.active.bg_fill = Color32::from_rgb(53, 78, 118);
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(12.0, 10.0);
    style.spacing.button_padding = Vec2::new(16.0, 10.0);
    style.spacing.interact_size.y = 36.0;
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(25.0));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(14.0));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(12.0));
    ctx.set_style(style);
}

fn card() -> Frame {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(12)
        .inner_margin(18)
}
fn muted(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(MUTED));
}
fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.13))
        .corner_radius(20)
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(12.0).strong().color(color));
        });
}
fn toggle(ui: &mut egui::Ui, on: &mut bool, label: &str) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(42.0, 24.0), egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, label)
    });
    let t = ui.ctx().animate_bool(response.id, *on);
    let color = if *on { ACCENT } else { BORDER };
    ui.painter().rect_filled(rect, 12, color);
    let x = egui::lerp((rect.left() + 12.0)..=(rect.right() - 12.0), t);
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 8.0, TEXT);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(3.0),
            14,
            Stroke::new(1.0_f32, ACCENT),
            egui::StrokeKind::Outside,
        );
    }
    response
}
fn option(ui: &mut egui::Ui, title: &str, detail: &str, value: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 62.0).max(100.0);
        ui.allocate_ui_with_layout(
            Vec2::new(width, 54.0),
            Layout::top_down(Align::LEFT),
            |ui| {
                ui.label(RichText::new(title).strong());
                muted(ui, detail);
            },
        );
        changed = toggle(ui, value, title).changed();
    });
    changed
}
#[cfg(target_os = "macos")]
fn permission_banner(
    ui: &mut egui::Ui,
    permissions: typer::permissions::PermissionStatus,
) -> Option<Action> {
    let mut action = None;
    Frame::new().fill(Color32::from_rgb(49, 25, 36)).stroke(Stroke::new(1.0_f32, DANGER.gamma_multiply(0.5)))
        .corner_radius(12).inner_margin(16).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Permissions need attention").strong().color(DANGER));
            if !permissions.accessibility { ui.label("Accessibility is required to type and inspect target windows."); }
            if !permissions.screen_recording { ui.label("Screen Recording is required for Copy from Screen."); }
            muted(ui, "Allow this installed AutoTyper app in Privacy & Security. After replacing an ad-hoc-signed build, you may need to remove and re-add its permission entry.");
            ui.horizontal_wrapped(|ui| {
                if !permissions.accessibility && ui.button("Fix Accessibility").clicked() { action = Some(Action::OpenPrivacy(false)); }
                if !permissions.screen_recording && ui.button("Fix Screen Recording").clicked() { action = Some(Action::OpenPrivacy(true)); }
                if ui.button("Check again").clicked() { action = Some(Action::RefreshPermissions); }
            });
        });
    action
}

fn preferences(ui: &mut egui::Ui, settings: &mut Settings) -> bool {
    let mut changed = false;
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Typing preferences").size(17.0).strong());
        muted(
            ui,
            "A little control before your clipboard becomes keystrokes.",
        );
        ui.add_space(8.0);
        changed |= option(
            ui,
            "Preview before typing",
            "Review the text and target before sending anything.",
            &mut settings.preview_before_typing,
        );
        ui.separator();
        changed |= option(
            ui,
            "Remove final Return",
            "Remove exactly one trailing newline, not all of them.",
            &mut settings.remove_final_return,
        );
    });
    ui.add_space(4.0);
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Delivery speed").size(17.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                pill(
                    ui,
                    &format!("{} ms / character", settings.character_delay_ms),
                    ACCENT,
                );
            });
        });
        muted(ui, "Slow down if a remote session drops characters.");
        ui.add_space(6.0);
        ui.spacing_mut().slider_width = (ui.available_width() - 12.0).max(100.0);
        changed |= ui
            .add(egui::Slider::new(&mut settings.character_delay_ms, 1..=1000).show_value(false))
            .changed();
        ui.horizontal(|ui| {
            muted(ui, "Faster");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                muted(ui, "More reliable")
            });
        });
        muted(ui, "Default: 20 ms, plus 10 ms between key transitions.");
    });
    changed
}

impl App {
    pub(super) fn render(&mut self, ctx: &egui::Context) {
        let preview = matches!(self.state, State::Preview(_));
        let idle = matches!(self.state, State::Idle);
        let mut action = None;
        let mut changed = false;
        let mut confirm = false;
        let mut cancel = false;
        let mut hide = false;
        egui::TopBottomPanel::bottom("footer")
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(24, 16)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if preview {
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            confirm = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Type text  →").color(BG).strong(),
                                    )
                                    .fill(ACCENT),
                                )
                                .clicked();
                        });
                    } else {
                        hide = ui.button("Hide to tray").clicked();
                        if matches!(self.state, State::Working(Work::Preparing | Work::Typing))
                            && ui.button("Stop typing").clicked()
                        {
                            action = Some(Action::Cancel);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    !matches!(self.state, State::Working(_)),
                                    egui::Button::new("Quit AutoTyper"),
                                )
                                .clicked()
                            {
                                action = Some(Action::Quit);
                            }
                        });
                    }
                });
            });
        egui::CentralPanel::default().frame(Frame::new().fill(BG).inner_margin(24)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(&self.logo).fit_to_exact_size(Vec2::splat(48.0)));
                ui.vertical(|ui| {
                    ui.heading("AutoTyper");
                    muted(ui, if preview { "Review once. Type with confidence." } else { "Your clipboard. Anywhere you work." });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (label, color) = match &self.state {
                        State::Idle if self.permissions.needs_attention() => ("Permissions needed", DANGER),
                        State::Idle => ("Ready", SUCCESS),
                        State::Preview(_) => ("Review", ACCENT),
                        State::Working(Work::Preparing) => ("Preparing", ACCENT),
                        State::Working(Work::Typing) => ("Typing", ACCENT),
                        State::Working(Work::Capturing) => ("Capturing", ACCENT),
                    };
                    pill(ui, label, color);
                });
            });
            ui.add_space(16.0);
            if let State::Preview(pending) = &self.state {
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    muted(ui, "DESTINATION");
                    ui.label(RichText::new(&pending.target.name).strong());
                    muted(ui, &format!("{} characters · Returns and Tabs are real key presses", pending.text.chars().count()));
                });
                ui.add_space(8.0);
                Frame::new().fill(Color32::from_rgb(8, 13, 23)).corner_radius(12).inner_margin(16).show(ui, |ui| {
                    egui::ScrollArea::both().max_height((ui.available_height()-44.0).max(80.0)).show(ui, |ui| {
                        let mut readonly = pending.text.as_str();
                        ui.add(egui::TextEdit::multiline(&mut readonly).font(TextStyle::Monospace)
                            .frame(false).desired_width(f32::INFINITY).desired_rows(12));
                    });
                });
                cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
            } else {
                ui.horizontal(|ui| {
                    for (page, label) in [(Page::Preferences, "Preferences"), (Page::Applications, "Applications")] {
                        if ui.add(egui::Button::new(label).selected(self.page == page)).clicked() { self.page = page; }
                    }
                });
                ui.add_space(8.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    #[cfg(target_os = "macos")]
                    if self.permissions.needs_attention() {
                        if let Some(permission_action) = permission_banner(ui, self.permissions) { action = Some(permission_action); }
                        ui.add_space(6.0);
                    }
                    if !self.status.is_empty() {
                        Frame::new().fill(Color32::from_rgb(25, 40, 61)).corner_radius(10).inner_margin(12).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(&self.status);
                        });
                        ui.add_space(6.0);
                    }
                    if !idle { muted(ui, "Controls unlock when the current operation finishes. Opening Settings stops typing safely."); }
                    ui.add_enabled_ui(idle, |ui| {
                        match self.page {
                            Page::Preferences => { changed = preferences(ui, &mut self.settings); }
                            Page::Applications => {
                                ui.label(RichText::new("Choose a destination").size(17.0).strong());
                                muted(ui, "Or focus a supported app and press Ctrl + Alt + V.");
                                for target in &self.targets {
                                    let label = if target.name.chars().count() > 70 { format!("{}…", target.name.chars().take(67).collect::<String>()) } else { target.name.clone() };
                                    if ui.add_sized([ui.available_width(), 52.0], egui::Button::new(format!("{label}   →")).fill(SURFACE).stroke(Stroke::new(1.0_f32, BORDER)).corner_radius(10)).clicked() {
                                        action = Some(Action::Type(Destination::Candidate(target.clone())));
                                    }
                                }
                                if self.targets.is_empty() {
                                    card().show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label("No supported applications found");
                                        muted(ui, "Open VS Code, Cursor, Zoom, Teams, or Webex to get started.");
                                    });
                                }
                            }
                        }
                        ui.add_space(10.0);
                        if ui.add_sized([ui.available_width(), 42.0], egui::Button::new(RichText::new("Copy text from screen   ↗").color(TEXT)).fill(Color32::from_rgb(39, 67, 109))).clicked() { action = Some(Action::Copy); }
                    });
                    ui.add_space(14.0);
                    ui.label(RichText::new("QUICK SHORTCUTS").size(11.0).strong().color(MUTED));
                    muted(ui, "Ctrl + Alt + V    Type clipboard");
                    muted(ui, "Ctrl + Alt + C    Copy from screen");
                    muted(ui, "Ctrl + Alt + Esc  Stop typing");
                    ui.add_space(8.0);
                    #[cfg(target_os = "macos")]
                    {
                        muted(ui, "Alt is Option on Mac. Allow Accessibility and Screen Recording, then restart.");
                        ui.horizontal_wrapped(|ui| {
                            if ui.small_button("Accessibility settings").clicked() { action = Some(Action::OpenPrivacy(false)); }
                            if ui.small_button("Screen recording settings").clicked() { action = Some(Action::OpenPrivacy(true)); }
                        });
                    }
                    #[cfg(target_os = "windows")]
                    muted(ui, "Windows blocks elevated targets. OCR needs an installed Windows OCR language.");
                    muted(ui, "Use English (US) on the receiving computer. Recognition stays on your device.");
                });
            }
        });
        if changed {
            self.save_settings();
        }
        if hide {
            self.hide(ctx);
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferences_render_without_a_native_window() {
        let ctx = egui::Context::default();
        configure(&ctx);
        let mut settings = Settings::default();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(620.0, 540.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(!preferences(ui, &mut settings));
                });
            },
        );
        assert!(!output.shapes.is_empty());
        assert!(settings.preview_before_typing);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn missing_permissions_render_a_red_warning_without_opening_settings() {
        let ctx = egui::Context::default();
        configure(&ctx);
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(permission_banner(
                    ui,
                    typer::permissions::PermissionStatus {
                        accessibility: false,
                        screen_recording: false,
                    }
                )
                .is_none());
            });
        });
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::epaint::Shape::Rect(rect) if rect.fill == Color32::from_rgb(49, 25, 36)
        )));
    }
}
