#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod platform;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod ui;

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn main() -> eframe::Result {
    let image = image::load_from_memory(include_bytes!("../assets/app.png"))
        .expect("bundled application icon is valid PNG")
        .resize(256, 256, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    let icon = eframe::egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("AutoTyper")
            .with_visible(false)
            .with_active(false)
            .with_icon(icon)
            .with_inner_size([760.0, 700.0])
            .with_min_inner_size([620.0, 540.0]),
        ..Default::default()
    };
    eframe::run_native(
        "AutoTyper",
        options,
        Box::new(|cc| Ok(Box::new(ui::App::new(cc)?))),
    )
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn main() {
    eprintln!("AutoTyper's desktop app supports macOS and Windows. Run `cargo test` to test its shared engine on this platform.");
    std::process::exit(1);
}
